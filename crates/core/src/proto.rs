//! Protocol Buffers for gRPC requests, with no protobuf library: read `.proto` files (or the
//! descriptors a server sends through reflection), then turn JSON into protobuf bytes and back
//! with the standard JSON mapping, and make an example message for the editor.
use base64::Engine as _;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Double,
    Float,
    Int64,
    Uint64,
    Int32,
    Fixed64,
    Fixed32,
    Bool,
    String,
    Bytes,
    Uint32,
    Sfixed32,
    Sfixed64,
    Sint32,
    Sint64,
    /// A message or enum, by full name (resolved after parsing).
    Named(String),
    Map(Box<Kind>, Box<Kind>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: String,
    pub json_name: String,
    pub number: u32,
    pub kind: Kind,
    pub repeated: bool,
    pub oneof: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Method {
    pub name: String,
    pub input: String,
    pub output: String,
    pub client_streaming: bool,
    pub server_streaming: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Service {
    /// Full name: package.Service
    pub name: String,
    pub methods: Vec<Method>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Schema {
    pub messages: BTreeMap<String, Message>,
    /// Enum values by name.
    pub enums: BTreeMap<String, Vec<(String, i32)>>,
    pub services: Vec<Service>,
}

// ---------------------------------------------------------------- .proto text

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Word(String),
    Str(String),
    Sym(char),
}

fn tokenize(src: &str) -> Result<Vec<(Tok, usize)>, String> {
    let mut out = vec![];
    let b: Vec<char> = src.chars().collect();
    let (mut i, mut line) = (0, 1);
    while i < b.len() {
        let c = b[i];
        if c == '\n' {
            line += 1;
            i += 1;
        } else if c.is_whitespace() {
            i += 1;
        } else if c == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && b.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') {
                if b[i] == '\n' {
                    line += 1;
                }
                i += 1;
            }
            i += 2;
        } else if c == '"' || c == '\'' {
            let q = c;
            let mut s = String::new();
            i += 1;
            while i < b.len() && b[i] != q {
                if b[i] == '\\' && i + 1 < b.len() {
                    i += 1;
                }
                s.push(b[i]);
                i += 1;
            }
            i += 1;
            out.push((Tok::Str(s), line));
        } else if c.is_alphanumeric() || c == '_' || c == '.' || ((c == '-' || c == '+') && b.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let mut s = String::from(c);
            i += 1;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_' || b[i] == '.') {
                s.push(b[i]);
                i += 1;
            }
            out.push((Tok::Word(s), line));
        } else {
            out.push((Tok::Sym(c), line));
            i += 1;
        }
    }
    Ok(out)
}

struct P {
    t: Vec<(Tok, usize)>,
    i: usize,
    package: String,
    proto2: bool,
    // collected with their scope, resolved at the end
    messages: Vec<(String, Message)>,
    enums: Vec<(String, Vec<(String, i32)>)>,
    services: Vec<Service>,
}

impl P {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i).map(|x| &x.0)
    }
    fn line(&self) -> usize {
        self.t.get(self.i.min(self.t.len().saturating_sub(1))).map(|x| x.1).unwrap_or(0)
    }
    fn err<T>(&self, m: &str) -> Result<T, String> {
        Err(format!("line {}: {m}", self.line()))
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.t.get(self.i).map(|x| x.0.clone());
        self.i += 1;
        t
    }
    fn word(&mut self) -> Result<String, String> {
        match self.next() {
            Some(Tok::Word(w)) => Ok(w),
            _ => {
                self.i -= 1;
                self.err("expected a name")
            }
        }
    }
    fn sym(&mut self, c: char) -> Result<(), String> {
        match self.next() {
            Some(Tok::Sym(x)) if x == c => Ok(()),
            _ => {
                self.i -= 1;
                self.err(&format!("expected '{c}'"))
            }
        }
    }
    fn is_sym(&self, c: char) -> bool {
        self.peek() == Some(&Tok::Sym(c))
    }
    fn is_word(&self, w: &str) -> bool {
        matches!(self.peek(), Some(Tok::Word(x)) if x == w)
    }
    /// Skip to the end of a statement or a balanced block.
    fn skip_statement(&mut self) {
        let mut depth = 0i32;
        while let Some(t) = self.next() {
            match t {
                Tok::Sym('{') => depth += 1,
                Tok::Sym('}') => {
                    depth -= 1;
                    if depth <= 0 {
                        return;
                    }
                }
                Tok::Sym(';') if depth == 0 => return,
                _ => {}
            }
        }
    }
    /// `[ ... ]` field options.
    fn skip_brackets(&mut self) {
        if self.is_sym('[') {
            let mut d = 0;
            while let Some(t) = self.next() {
                match t {
                    Tok::Sym('[') => d += 1,
                    Tok::Sym(']') => {
                        d -= 1;
                        if d == 0 {
                            return;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn file(&mut self) -> Result<(), String> {
        while let Some(t) = self.peek().cloned() {
            match t {
                Tok::Word(w) if w == "syntax" || w == "edition" => {
                    self.next();
                    self.sym('=')?;
                    if let Some(Tok::Str(s)) = self.next() {
                        self.proto2 = s == "proto2";
                    }
                    self.sym(';')?;
                }
                Tok::Word(w) if w == "package" => {
                    self.next();
                    self.package = self.word()?;
                    self.sym(';')?;
                }
                Tok::Word(w) if w == "message" => {
                    let scope = self.package.clone();
                    self.message(&scope)?
                }
                Tok::Word(w) if w == "enum" => {
                    let scope = self.package.clone();
                    self.enumeration(&scope)?
                }
                Tok::Word(w) if w == "service" => self.service()?,
                Tok::Sym(';') => {
                    self.next();
                }
                _ => self.skip_statement(), // import, option, extend
            }
        }
        Ok(())
    }

    fn full(scope: &str, name: &str) -> String {
        if scope.is_empty() { name.to_string() } else { format!("{scope}.{name}") }
    }

    fn message(&mut self, scope: &str) -> Result<(), String> {
        self.next(); // message
        let name = Self::full(scope, &self.word()?);
        self.sym('{')?;
        let mut m = Message::default();
        self.body(&name, &mut m, None)?;
        self.messages.push((name, m));
        Ok(())
    }

    /// Message body (also a oneof's), up to its closing brace.
    fn body(&mut self, name: &str, m: &mut Message, oneof: Option<&str>) -> Result<(), String> {
        loop {
            let Some(t) = self.peek().cloned() else { return self.err("missing '}'") };
            match t {
                Tok::Sym('}') => {
                    self.next();
                    return Ok(());
                }
                Tok::Sym(';') => {
                    self.next();
                }
                Tok::Word(w) => match w.as_str() {
                    "message" if oneof.is_none() => self.message(name)?,
                    "enum" if oneof.is_none() => self.enumeration(name)?,
                    "oneof" if oneof.is_none() => {
                        self.next();
                        let o = self.word()?;
                        self.sym('{')?;
                        self.body(name, m, Some(&o))?;
                    }
                    "option" | "reserved" | "extensions" | "extend" => self.skip_statement(),
                    "map" => {
                        self.next();
                        self.sym('<')?;
                        let k = scalar(&self.word()?).ok_or("bad map key type")?;
                        self.sym(',')?;
                        let vt = self.word()?;
                        let v = scalar(&vt).unwrap_or(Kind::Named(format!("?{name}|{vt}")));
                        self.sym('>')?;
                        self.field_rest(m, Kind::Map(Box::new(k), Box::new(v)), false, oneof)?;
                    }
                    _ => {
                        let mut repeated = false;
                        let mut ty = self.word()?;
                        if ty == "repeated" || ty == "optional" || ty == "required" {
                            repeated = ty == "repeated";
                            ty = self.word()?;
                        }
                        if ty == "group" {
                            return self.err("proto2 groups are not supported");
                        }
                        let kind = scalar(&ty).unwrap_or(Kind::Named(format!("?{name}|{ty}")));
                        self.field_rest(m, kind, repeated, oneof)?;
                    }
                },
                _ => return self.err("unexpected symbol in a message"),
            }
        }
    }

    fn field_rest(&mut self, m: &mut Message, kind: Kind, repeated: bool, oneof: Option<&str>) -> Result<(), String> {
        let fname = self.word()?;
        self.sym('=')?;
        let num = self.word()?.parse::<u32>().map_err(|_| format!("line {}: bad field number", self.line()))?;
        let mut json_name = camel(&fname);
        if self.is_sym('[') {
            // keep json_name if one is set
            let start = self.i;
            self.skip_brackets();
            let opts = &self.t[start..self.i];
            for w in opts.windows(3) {
                if let [(Tok::Word(k), _), (Tok::Sym('='), _), (Tok::Str(v), _)] = w {
                    if k == "json_name" {
                        json_name = v.clone();
                    }
                }
            }
        }
        self.sym(';')?;
        m.fields.push(Field { name: fname, json_name, number: num, kind, repeated, oneof: oneof.map(str::to_string) });
        Ok(())
    }

    fn enumeration(&mut self, scope: &str) -> Result<(), String> {
        self.next();
        let name = Self::full(scope, &self.word()?);
        self.sym('{')?;
        let mut vals = vec![];
        loop {
            match self.peek().cloned() {
                Some(Tok::Sym('}')) => {
                    self.next();
                    break;
                }
                Some(Tok::Word(w)) if w == "option" || w == "reserved" => self.skip_statement(),
                Some(Tok::Word(w)) => {
                    self.next();
                    self.sym('=')?;
                    let n = self.word()?.parse::<i32>().map_err(|_| format!("line {}: bad enum value", self.line()))?;
                    self.skip_brackets();
                    self.sym(';')?;
                    vals.push((w, n));
                }
                Some(Tok::Sym(';')) => {
                    self.next();
                }
                _ => return self.err("unexpected symbol in an enum"),
            }
        }
        self.enums.push((name, vals));
        Ok(())
    }

    fn service(&mut self) -> Result<(), String> {
        self.next();
        let short = self.word()?;
        let name = Self::full(&self.package, &short);
        self.sym('{')?;
        let mut methods = vec![];
        loop {
            match self.peek().cloned() {
                Some(Tok::Sym('}')) => {
                    self.next();
                    break;
                }
                Some(Tok::Word(w)) if w == "rpc" => {
                    self.next();
                    let mname = self.word()?;
                    let arg = |p: &mut P| -> Result<(bool, String), String> {
                        p.sym('(')?;
                        let mut t = p.word()?;
                        let stream = t == "stream" && !p.is_sym(')');
                        if stream {
                            t = p.word()?;
                        }
                        p.sym(')')?;
                        Ok((stream, t))
                    };
                    let (cs, input) = arg(self)?;
                    if !self.is_word("returns") {
                        return self.err("expected 'returns'");
                    }
                    self.next();
                    let (ss, output) = arg(self)?;
                    if self.is_sym('{') {
                        self.skip_statement();
                    } else {
                        self.sym(';')?;
                    }
                    methods.push(Method { name: mname, input: format!("?{}|{input}", self.package), output: format!("?{}|{output}", self.package), client_streaming: cs, server_streaming: ss });
                }
                Some(Tok::Sym(';')) => {
                    self.next();
                }
                Some(_) => self.skip_statement(),
                None => return self.err("missing '}'"),
            }
        }
        self.services.push(Service { name, methods });
        Ok(())
    }
}

fn scalar(t: &str) -> Option<Kind> {
    Some(match t {
        "double" => Kind::Double,
        "float" => Kind::Float,
        "int64" => Kind::Int64,
        "uint64" => Kind::Uint64,
        "int32" => Kind::Int32,
        "fixed64" => Kind::Fixed64,
        "fixed32" => Kind::Fixed32,
        "bool" => Kind::Bool,
        "string" => Kind::String,
        "bytes" => Kind::Bytes,
        "uint32" => Kind::Uint32,
        "sfixed32" => Kind::Sfixed32,
        "sfixed64" => Kind::Sfixed64,
        "sint32" => Kind::Sint32,
        "sint64" => Kind::Sint64,
        _ => return None,
    })
}

/// foo_bar_baz → fooBarBaz (protobuf's default json_name).
fn camel(s: &str) -> String {
    let mut out = String::new();
    let mut up = false;
    for c in s.chars() {
        if c == '_' {
            up = true;
        } else if up {
            out.extend(c.to_uppercase());
            up = false;
        } else {
            out.push(c);
        }
    }
    out
}

/// The well-known types files import (google/protobuf/*.proto), so they need not be pasted.
const WELL_KNOWN: &str = r#"
syntax = "proto3"; package google.protobuf;
message Empty {}
message Timestamp { int64 seconds = 1; int32 nanos = 2; }
message Duration { int64 seconds = 1; int32 nanos = 2; }
message DoubleValue { double value = 1; } message FloatValue { float value = 1; }
message Int64Value { int64 value = 1; } message UInt64Value { uint64 value = 1; }
message Int32Value { int32 value = 1; } message UInt32Value { uint32 value = 1; }
message BoolValue { bool value = 1; } message StringValue { string value = 1; } message BytesValue { bytes value = 1; }
message Struct { map<string, Value> fields = 1; }
message Value { oneof kind { NullValue null_value = 1; double number_value = 2; string string_value = 3; bool bool_value = 4; Struct struct_value = 5; ListValue list_value = 6; } }
enum NullValue { NULL_VALUE = 0; }
message ListValue { repeated Value values = 1; }
message FieldMask { repeated string paths = 1; }
message Any { string type_url = 1; bytes value = 2; }
"#;

impl Schema {
    /// Read one or more .proto files (pasted together is fine; imports are not fetched).
    pub fn parse(files: &[&str]) -> Result<Schema, String> {
        let mut raw = vec![];
        for (n, src) in std::iter::once(WELL_KNOWN).chain(files.iter().copied()).enumerate() {
            let mut p = P { t: tokenize(src)?, i: 0, package: String::new(), proto2: false, messages: vec![], enums: vec![], services: vec![] };
            p.file().map_err(|e| if n == 0 { e } else if files.len() > 1 { format!("file {n}, {e}") } else { e })?;
            raw.push(p);
        }
        let mut s = Schema::default();
        for p in &raw {
            s.messages.extend(p.messages.iter().cloned());
            s.enums.extend(p.enums.iter().cloned());
            s.services.extend(p.services.iter().cloned());
        }
        s.resolve()?;
        Ok(s)
    }

    /// Turn the parser's `?scope|Name` placeholders into full names (protobuf scoping:
    /// the innermost scope first, then outwards; a leading dot is already full).
    fn resolve(&mut self) -> Result<(), String> {
        let known: std::collections::HashSet<String> = self.messages.keys().chain(self.enums.keys()).cloned().collect();
        let find = |raw: &str| -> Result<String, String> {
            let Some(rest) = raw.strip_prefix('?') else { return Ok(raw.to_string()) };
            let (scope, name) = rest.split_once('|').unwrap_or(("", rest));
            if let Some(full) = name.strip_prefix('.') {
                return known.contains(full).then(|| full.to_string()).ok_or_else(|| format!("unknown type {name}"));
            }
            let mut sc = scope.to_string();
            loop {
                let cand = if sc.is_empty() { name.to_string() } else { format!("{sc}.{name}") };
                if known.contains(&cand) {
                    return Ok(cand);
                }
                if sc.is_empty() {
                    return Err(format!("unknown type {name} (paste the .proto file that defines it too)"));
                }
                sc = sc.rsplit_once('.').map(|x| x.0.to_string()).unwrap_or_default();
            }
        };
        let fix = |k: &mut Kind| -> Result<(), String> {
            match k {
                Kind::Named(n) => *n = find(n)?,
                Kind::Map(_, v) => {
                    if let Kind::Named(n) = v.as_mut() {
                        *n = find(n)?;
                    }
                }
                _ => {}
            }
            Ok(())
        };
        for m in self.messages.values_mut() {
            for f in &mut m.fields {
                fix(&mut f.kind)?;
            }
        }
        for s in &mut self.services {
            for m in &mut s.methods {
                m.input = find(&m.input)?;
                m.output = find(&m.output)?;
            }
        }
        Ok(())
    }

    pub fn method(&self, full: &str) -> Option<&Method> {
        // "pkg.Service/Method" or "pkg.Service.Method"
        let (svc, m) = full.rsplit_once('/').or_else(|| full.rsplit_once('.'))?;
        self.services.iter().find(|s| s.name == svc)?.methods.iter().find(|x| x.name == m)
    }

    /// "pkg.Service/Method" for every method, for the method picker.
    pub fn method_names(&self) -> Vec<String> {
        self.services.iter().flat_map(|s| s.methods.iter().map(move |m| format!("{}/{}", s.name, m.name))).collect()
    }
}

// ---------------------------------------------------------------- wire format

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn get_varint(b: &[u8], i: &mut usize) -> Result<u64, String> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let x = *b.get(*i).ok_or("message ended early")?;
        *i += 1;
        v |= ((x & 0x7f) as u64) << shift;
        if x < 0x80 {
            return Ok(v);
        }
    }
    Err("bad varint".into())
}

fn put_tag(out: &mut Vec<u8>, num: u32, wire: u8) {
    put_varint(out, ((num as u64) << 3) | wire as u64);
}

fn put_len(out: &mut Vec<u8>, num: u32, bytes: &[u8]) {
    put_tag(out, num, 2);
    put_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

/// One field read off the wire: number, wire type, and its raw value.
pub enum Raw<'a> {
    Varint(u64),
    Fixed64([u8; 8]),
    Bytes(&'a [u8]),
    Fixed32([u8; 4]),
}

pub fn read_fields(b: &[u8]) -> Result<Vec<(u32, Raw<'_>)>, String> {
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let tag = get_varint(b, &mut i)?;
        let (num, wire) = ((tag >> 3) as u32, (tag & 7) as u8);
        let raw = match wire {
            0 => Raw::Varint(get_varint(b, &mut i)?),
            1 => {
                let v = b.get(i..i + 8).ok_or("message ended early")?;
                i += 8;
                Raw::Fixed64(v.try_into().unwrap_or_default())
            }
            2 => {
                let n = get_varint(b, &mut i)? as usize;
                let v = b.get(i..i + n).ok_or("message ended early")?;
                i += n;
                Raw::Bytes(v)
            }
            5 => {
                let v = b.get(i..i + 4).ok_or("message ended early")?;
                i += 4;
                Raw::Fixed32(v.try_into().unwrap_or_default())
            }
            w => return Err(format!("unsupported wire type {w}")),
        };
        out.push((num, raw));
    }
    Ok(out)
}

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

fn as_i64(v: &Value) -> Result<i64, String> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64)).ok_or_else(|| format!("{n} is not a whole number")),
        Value::String(s) => s.trim().parse().map_err(|_| format!("\"{s}\" is not a whole number")),
        Value::Bool(b) => Ok(*b as i64),
        _ => Err(format!("{v} is not a number")),
    }
}

fn as_u64(v: &Value) -> Result<u64, String> {
    match v {
        Value::Number(n) => n.as_u64().ok_or_else(|| format!("{n} is not a positive whole number")),
        Value::String(s) => s.trim().parse().map_err(|_| format!("\"{s}\" is not a positive whole number")),
        _ => Err(format!("{v} is not a number")),
    }
}

fn as_f64(v: &Value) -> Result<f64, String> {
    match v {
        Value::Number(n) => n.as_f64().ok_or("bad number".into()),
        Value::String(s) => match s.as_str() {
            "NaN" => Ok(f64::NAN),
            "Infinity" => Ok(f64::INFINITY),
            "-Infinity" => Ok(f64::NEG_INFINITY),
            s => s.parse().map_err(|_| format!("\"{s}\" is not a number")),
        },
        _ => Err(format!("{v} is not a number")),
    }
}

impl Schema {
    /// JSON → protobuf bytes for message `name`.
    pub fn encode(&self, name: &str, v: &Value) -> Result<Vec<u8>, String> {
        let mut out = vec![];
        if let Some(special) = self.encode_wkt(name, v)? {
            return Ok(special);
        }
        let m = self.messages.get(name).ok_or_else(|| format!("unknown message {name}"))?;
        let obj = match v {
            Value::Object(o) => o,
            Value::Null => return Ok(out),
            _ => return Err(format!("{name} needs a JSON object, not {v}")),
        };
        for (k, val) in obj {
            let f = m.fields.iter().find(|f| f.name == *k || f.json_name == *k).ok_or_else(|| format!("{name} has no field \"{k}\""))?;
            if val.is_null() && !matches!(&f.kind, Kind::Named(n) if n == "google.protobuf.Value") {
                continue;
            }
            self.encode_field(&mut out, f, val).map_err(|e| format!("{k}: {e}"))?;
        }
        Ok(out)
    }

    fn encode_field(&self, out: &mut Vec<u8>, f: &Field, v: &Value) -> Result<(), String> {
        if let Kind::Map(k, val) = &f.kind {
            let Value::Object(o) = v else { return Err("needs a JSON object".into()) };
            for (key, item) in o {
                let mut entry = vec![];
                let kv = match k.as_ref() {
                    Kind::Bool => Value::Bool(key == "true"),
                    Kind::String => Value::String(key.clone()),
                    _ => Value::String(key.clone()),
                };
                self.encode_one(&mut entry, 1, k, &kv)?;
                self.encode_one(&mut entry, 2, val, item)?;
                put_len(out, f.number, &entry);
            }
            return Ok(());
        }
        if f.repeated {
            let Value::Array(a) = v else { return Err("needs a JSON array".into()) };
            let packable = !matches!(f.kind, Kind::String | Kind::Bytes) && !matches!(&f.kind, Kind::Named(n) if self.messages.contains_key(n));
            if packable {
                let mut packed = vec![];
                for item in a {
                    self.encode_scalar(&mut packed, &f.kind, item)?;
                }
                put_len(out, f.number, &packed);
            } else {
                for item in a {
                    self.encode_one(out, f.number, &f.kind, item)?;
                }
            }
            return Ok(());
        }
        self.encode_one(out, f.number, &f.kind, v)
    }

    fn wire(&self, k: &Kind) -> u8 {
        match k {
            Kind::Double | Kind::Fixed64 | Kind::Sfixed64 => 1,
            Kind::Float | Kind::Fixed32 | Kind::Sfixed32 => 5,
            Kind::String | Kind::Bytes | Kind::Map(..) => 2,
            Kind::Named(n) if self.messages.contains_key(n) => 2,
            _ => 0,
        }
    }

    fn encode_one(&self, out: &mut Vec<u8>, num: u32, k: &Kind, v: &Value) -> Result<(), String> {
        match k {
            Kind::String => put_len(out, num, v.as_str().ok_or_else(|| format!("{v} is not a string"))?.as_bytes()),
            Kind::Bytes => {
                let s = v.as_str().ok_or("bytes are a base64 string")?;
                let raw = b64().decode(s.trim()).or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(s.trim())).map_err(|_| "bytes are a base64 string".to_string())?;
                put_len(out, num, &raw)
            }
            Kind::Named(n) if self.messages.contains_key(n) => put_len(out, num, &self.encode(n, v)?),
            _ => {
                put_tag(out, num, self.wire(k));
                self.encode_scalar(out, k, v)?;
            }
        }
        Ok(())
    }

    /// A scalar's value bytes (no tag): varints, fixed, floats, enums.
    fn encode_scalar(&self, out: &mut Vec<u8>, k: &Kind, v: &Value) -> Result<(), String> {
        match k {
            Kind::Double => out.extend(as_f64(v)?.to_le_bytes()),
            Kind::Float => out.extend((as_f64(v)? as f32).to_le_bytes()),
            Kind::Int64 | Kind::Int32 => put_varint(out, as_i64(v)? as u64),
            Kind::Uint64 | Kind::Uint32 => put_varint(out, as_u64(v)?),
            Kind::Sint32 | Kind::Sint64 => {
                let n = as_i64(v)?;
                put_varint(out, ((n << 1) ^ (n >> 63)) as u64)
            }
            Kind::Fixed64 => out.extend(as_u64(v)?.to_le_bytes()),
            Kind::Sfixed64 => out.extend(as_i64(v)?.to_le_bytes()),
            Kind::Fixed32 => out.extend((as_u64(v)? as u32).to_le_bytes()),
            Kind::Sfixed32 => out.extend((as_i64(v)? as i32).to_le_bytes()),
            Kind::Bool => put_varint(out, v.as_bool().ok_or_else(|| format!("{v} is not true or false"))? as u64),
            Kind::Named(n) => {
                let vals = self.enums.get(n).ok_or_else(|| format!("unknown type {n}"))?;
                let num = match v {
                    Value::String(s) => vals.iter().find(|(name, _)| name == s).map(|x| x.1).ok_or_else(|| format!("{n} has no value {s}"))?,
                    _ => as_i64(v)? as i32,
                };
                put_varint(out, num as i64 as u64)
            }
            _ => return Err("unsupported type".into()),
        }
        Ok(())
    }

    /// The special JSON forms of the well-known types.
    fn encode_wkt(&self, name: &str, v: &Value) -> Result<Option<Vec<u8>>, String> {
        let mut out = vec![];
        match name {
            "google.protobuf.Timestamp" => {
                let s = v.as_str().ok_or("a Timestamp is a string like 2024-01-31T10:00:00Z")?;
                let (secs, nanos) = parse_rfc3339(s).ok_or_else(|| format!("\"{s}\" is not a time like 2024-01-31T10:00:00Z"))?;
                self.encode_secs(&mut out, secs, nanos);
            }
            "google.protobuf.Duration" => {
                let s = v.as_str().and_then(|s| s.strip_suffix('s')).ok_or("a Duration is a string like \"1.5s\"")?;
                let f: f64 = s.parse().map_err(|_| "a Duration is a string like \"1.5s\"")?;
                self.encode_secs(&mut out, f.trunc() as i64, ((f.fract()) * 1e9).round() as i32);
            }
            n if n.starts_with("google.protobuf.") && n.ends_with("Value") && !matches!(n, "google.protobuf.Value" | "google.protobuf.ListValue") => {
                let f = &self.messages[n].fields[0];
                self.encode_one(&mut out, 1, &f.kind, v)?;
            }
            "google.protobuf.Struct" => {
                let Value::Object(o) = v else { return Err("a Struct is a JSON object".into()) };
                for (k, item) in o {
                    let mut entry = vec![];
                    put_len(&mut entry, 1, k.as_bytes());
                    put_len(&mut entry, 2, &self.encode("google.protobuf.Value", item)?);
                    put_len(&mut out, 1, &entry);
                }
            }
            "google.protobuf.ListValue" => {
                let Value::Array(a) = v else { return Err("a ListValue is a JSON array".into()) };
                for item in a {
                    put_len(&mut out, 1, &self.encode("google.protobuf.Value", item)?);
                }
            }
            "google.protobuf.Value" => match v {
                Value::Null => {
                    put_tag(&mut out, 1, 0);
                    put_varint(&mut out, 0)
                }
                Value::Number(n) => {
                    put_tag(&mut out, 2, 1);
                    out.extend(n.as_f64().unwrap_or(0.0).to_le_bytes())
                }
                Value::String(s) => put_len(&mut out, 3, s.as_bytes()),
                Value::Bool(b) => {
                    put_tag(&mut out, 4, 0);
                    put_varint(&mut out, *b as u64)
                }
                Value::Object(_) => put_len(&mut out, 5, &self.encode("google.protobuf.Struct", v)?),
                Value::Array(_) => put_len(&mut out, 6, &self.encode("google.protobuf.ListValue", v)?),
            },
            _ => return Ok(None),
        }
        Ok(Some(out))
    }

    fn encode_secs(&self, out: &mut Vec<u8>, secs: i64, nanos: i32) {
        if secs != 0 {
            put_tag(out, 1, 0);
            put_varint(out, secs as u64);
        }
        if nanos != 0 {
            put_tag(out, 2, 0);
            put_varint(out, nanos as i64 as u64);
        }
    }

    /// Protobuf bytes → JSON for message `name` (proto field names; defaults shown).
    pub fn decode(&self, name: &str, b: &[u8]) -> Result<Value, String> {
        let m = self.messages.get(name).ok_or_else(|| format!("unknown message {name}"))?;
        let mut o = Map::new();
        for (num, raw) in read_fields(b)? {
            let Some(f) = m.fields.iter().find(|f| f.number == num) else { continue };
            match &f.kind {
                Kind::Map(k, v) => {
                    let Raw::Bytes(entry) = raw else { continue };
                    let (mut key, mut val) = (Value::Null, Value::Null);
                    for (n, r) in read_fields(entry)? {
                        if n == 1 {
                            key = self.decode_one(k, r)?;
                        } else if n == 2 {
                            val = self.decode_one(v, r)?;
                        }
                    }
                    let key = match key {
                        Value::String(s) => s,
                        Value::Null => self.default_of(k).as_str().map(str::to_string).unwrap_or_default(),
                        other => other.to_string(),
                    };
                    let val = if val.is_null() { self.default_of(v) } else { val };
                    o.entry(f.name.clone()).or_insert_with(|| json!({})).as_object_mut().map(|m| m.insert(key, val));
                }
                k if f.repeated => {
                    let list = o.entry(f.name.clone()).or_insert_with(|| json!([]));
                    let Value::Array(list) = list else { continue };
                    match raw {
                        // packed scalars
                        Raw::Bytes(bytes) if self.wire(k) != 2 => {
                            let mut i = 0;
                            while i < bytes.len() {
                                let r = match self.wire(k) {
                                    0 => Raw::Varint(get_varint(bytes, &mut i)?),
                                    1 => {
                                        let x: [u8; 8] = bytes.get(i..i + 8).ok_or("bad packed field")?.try_into().unwrap_or_default();
                                        i += 8;
                                        Raw::Fixed64(x)
                                    }
                                    _ => {
                                        let x: [u8; 4] = bytes.get(i..i + 4).ok_or("bad packed field")?.try_into().unwrap_or_default();
                                        i += 4;
                                        Raw::Fixed32(x)
                                    }
                                };
                                list.push(self.decode_one(k, r)?);
                            }
                        }
                        r => list.push(self.decode_one(k, r)?),
                    }
                }
                k => {
                    let v = self.decode_one(k, raw)?;
                    o.insert(f.name.clone(), v);
                }
            }
        }
        // defaults for fields not sent (proto3 leaves them out), except oneof members
        for f in &m.fields {
            if f.oneof.is_none() && !o.contains_key(&f.name) {
                let d = if f.repeated { json!([]) } else if matches!(f.kind, Kind::Map(..)) { json!({}) } else { self.default_of(&f.kind) };
                o.insert(f.name.clone(), d);
            }
        }
        Ok(self.decode_wkt(name, Value::Object(o)))
    }

    fn default_of(&self, k: &Kind) -> Value {
        match k {
            Kind::String | Kind::Bytes => json!(""),
            Kind::Bool => json!(false),
            Kind::Int64 | Kind::Uint64 | Kind::Fixed64 | Kind::Sfixed64 | Kind::Sint64 => json!("0"),
            Kind::Named(n) => match self.enums.get(n) {
                Some(vals) => vals.iter().find(|x| x.1 == 0).map(|x| json!(x.0)).unwrap_or(json!(0)),
                None => Value::Null,
            },
            Kind::Map(..) => json!({}),
            _ => json!(0),
        }
    }

    fn decode_one(&self, k: &Kind, raw: Raw) -> Result<Value, String> {
        Ok(match (k, raw) {
            (Kind::String, Raw::Bytes(b)) => json!(String::from_utf8_lossy(b)),
            (Kind::Bytes, Raw::Bytes(b)) => {
                json!(b64().encode(b))
            }
            (Kind::Named(n), Raw::Bytes(b)) if self.messages.contains_key(n) => self.decode(n, b)?,
            (Kind::Named(n), Raw::Varint(v)) => match self.enums.get(n).and_then(|vals| vals.iter().find(|x| x.1 == v as i32)) {
                Some((name, _)) => json!(name),
                None => json!(v as i32),
            },
            (Kind::Bool, Raw::Varint(v)) => json!(v != 0),
            (Kind::Int32, Raw::Varint(v)) => json!(v as i32),
            (Kind::Uint32, Raw::Varint(v)) => json!(v as u32),
            (Kind::Int64, Raw::Varint(v)) => json!((v as i64).to_string()),
            (Kind::Uint64, Raw::Varint(v)) => json!(v.to_string()),
            (Kind::Sint32, Raw::Varint(v)) => json!(((v >> 1) as i64 ^ -((v & 1) as i64)) as i32),
            (Kind::Sint64, Raw::Varint(v)) => json!(((v >> 1) as i64 ^ -((v & 1) as i64)).to_string()),
            (Kind::Double, Raw::Fixed64(b)) => num(f64::from_le_bytes(b)),
            (Kind::Fixed64, Raw::Fixed64(b)) => json!(u64::from_le_bytes(b).to_string()),
            (Kind::Sfixed64, Raw::Fixed64(b)) => json!(i64::from_le_bytes(b).to_string()),
            (Kind::Float, Raw::Fixed32(b)) => num(f32::from_le_bytes(b) as f64),
            (Kind::Fixed32, Raw::Fixed32(b)) => json!(u32::from_le_bytes(b)),
            (Kind::Sfixed32, Raw::Fixed32(b)) => json!(i32::from_le_bytes(b)),
            _ => return Err("a field's type on the wire does not match the .proto".into()),
        })
    }

    fn decode_wkt(&self, name: &str, v: Value) -> Value {
        let n = |k: &str| v[k].as_str().and_then(|s| s.parse::<i64>().ok()).or(v[k].as_i64()).unwrap_or(0);
        match name {
            "google.protobuf.Timestamp" => json!(fmt_rfc3339(n("seconds"), n("nanos"))),
            "google.protobuf.Duration" => {
                let (s, ns) = (n("seconds"), n("nanos"));
                json!(if ns == 0 { format!("{s}s") } else { format!("{}s", (s as f64 + ns as f64 / 1e9)) })
            }
            "google.protobuf.Struct" => v["fields"].clone(),
            "google.protobuf.ListValue" => v["values"].clone(),
            "google.protobuf.Value" => {
                let o = v.as_object().cloned().unwrap_or_default();
                o.into_iter().find(|(k, x)| k != "null_value" && !x.is_null()).map(|x| x.1).unwrap_or(Value::Null)
            }
            n if n.starts_with("google.protobuf.") && n.ends_with("Value") => v["value"].clone(),
            "google.protobuf.Empty" => json!({}),
            _ => v,
        }
    }

    /// A message with every field filled in, for the editor's "Example message".
    pub fn example(&self, name: &str) -> Value {
        self.example_at(name, 0)
    }

    fn example_at(&self, name: &str, depth: usize) -> Value {
        match name {
            "google.protobuf.Timestamp" => return json!("2024-01-31T10:00:00Z"),
            "google.protobuf.Duration" => return json!("1.5s"),
            "google.protobuf.Struct" => return json!({ "key": "value" }),
            "google.protobuf.Value" => return json!("value"),
            "google.protobuf.ListValue" => return json!([]),
            "google.protobuf.Empty" => return json!({}),
            _ => {}
        }
        let Some(m) = self.messages.get(name) else { return Value::Null };
        if name.starts_with("google.protobuf.") && name.ends_with("Value") {
            return self.example_kind(&m.fields[0].kind, depth);
        }
        let mut o = Map::new();
        let mut oneofs = std::collections::HashSet::new();
        for f in &m.fields {
            if let Some(g) = &f.oneof {
                if !oneofs.insert(g.clone()) {
                    continue; // one member of each oneof
                }
            }
            let v = match &f.kind {
                Kind::Map(k, v) => json!({ self.example_kind(k, depth).as_str().unwrap_or("key"): self.example_kind(v, depth + 1) }),
                k => self.example_kind(k, depth + 1),
            };
            o.insert(f.name.clone(), if f.repeated { json!([v]) } else { v });
        }
        Value::Object(o)
    }

    fn example_kind(&self, k: &Kind, depth: usize) -> Value {
        match k {
            Kind::String => json!("text"),
            Kind::Bytes => json!("aGVsbG8="),
            Kind::Bool => json!(true),
            Kind::Double | Kind::Float => json!(1.5),
            Kind::Int64 | Kind::Uint64 | Kind::Fixed64 | Kind::Sfixed64 | Kind::Sint64 => json!("1"),
            Kind::Named(n) if self.messages.contains_key(n) => {
                if depth > 5 { json!({}) } else { self.example_at(n, depth) }
            }
            Kind::Named(n) => self.enums.get(n).and_then(|v| v.first()).map(|x| json!(x.0)).unwrap_or(json!(0)),
            Kind::Map(..) => json!({}),
            _ => json!(1),
        }
    }
}

fn num(f: f64) -> Value {
    if f.is_finite() { json!(f) } else if f.is_nan() { json!("NaN") } else if f > 0.0 { json!("Infinity") } else { json!("-Infinity") }
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, d)
}

/// 2024-01-31T10:00:00.5Z or with an offset (+05:30) → (seconds, nanos) since 1970, UTC.
fn parse_rfc3339(s: &str) -> Option<(i64, i32)> {
    let s = s.trim();
    let (date, rest) = s.split_once(['T', 't', ' '])?;
    let mut d = date.split('-');
    let (y, mo, da) = (d.next()?.parse::<i64>().ok()?, d.next()?.parse::<i64>().ok()?, d.next()?.parse::<i64>().ok()?);
    let (time, off) = if let Some(t) = rest.strip_suffix(['Z', 'z']) {
        (t, 0)
    } else {
        let i = rest.rfind(['+', '-'])?;
        let (t, o) = rest.split_at(i);
        let sign = if o.starts_with('-') { -1 } else { 1 };
        let (h, m) = o[1..].split_once(':')?;
        (t, sign * (h.parse::<i64>().ok()? * 3600 + m.parse::<i64>().ok()? * 60))
    };
    let mut t = time.split(':');
    let (h, mi) = (t.next()?.parse::<i64>().ok()?, t.next()?.parse::<i64>().ok()?);
    let sec = t.next()?;
    let (whole, frac) = sec.split_once('.').unwrap_or((sec, ""));
    let nanos = if frac.is_empty() { 0 } else { format!("{:0<9}", &frac[..frac.len().min(9)]).parse::<i32>().ok()? };
    Some((days_from_civil(y, mo, da) * 86400 + h * 3600 + mi * 60 + whole.parse::<i64>().ok()? - off, nanos))
}

fn fmt_rfc3339(secs: i64, nanos: i64) -> String {
    let (y, m, d) = civil_from_days(secs.div_euclid(86400));
    let t = secs.rem_euclid(86400);
    let frac = if nanos == 0 { String::new() } else { format!(".{}", format!("{nanos:09}").trim_end_matches('0')) };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}{frac}Z", t / 3600, t % 3600 / 60, t % 60)
}

// ---------------------------------------------------------------- gRPC framing

/// One gRPC message: a flag byte (not compressed), its length, the bytes.
pub fn frame(msg: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(msg.len() + 5);
    out.push(0);
    out.extend((msg.len() as u32).to_be_bytes());
    out.extend_from_slice(msg);
    out
}

/// Split a gRPC response body into its messages.
pub fn unframe(b: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let mut out = vec![];
    let mut i = 0;
    while i + 5 <= b.len() {
        if b[i] != 0 {
            return Err("the server sent a compressed message (not supported yet)".into());
        }
        let n = u32::from_be_bytes([b[i + 1], b[i + 2], b[i + 3], b[i + 4]]) as usize;
        let m = b.get(i + 5..i + 5 + n).ok_or("a message was cut short")?;
        out.push(m.to_vec());
        i += 5 + n;
    }
    Ok(out)
}

// ---------------------------------------------------------------- server reflection

/// ServerReflectionRequest { list_services = 7 } or { file_containing_symbol = 4 }.
pub fn reflection_request(symbol: Option<&str>) -> Vec<u8> {
    let mut out = vec![];
    match symbol {
        Some(s) => put_len(&mut out, 4, s.as_bytes()),
        None => put_len(&mut out, 7, b"*"),
    }
    out
}

/// What a ServerReflectionResponse holds: service names, or FileDescriptorProto bytes.
pub fn reflection_response(b: &[u8]) -> Result<(Vec<String>, Vec<Vec<u8>>), String> {
    let (mut services, mut files) = (vec![], vec![]);
    for (n, r) in read_fields(b)? {
        let Raw::Bytes(inner) = r else { continue };
        match n {
            4 => files.extend(read_fields(inner)?.into_iter().filter_map(|(k, r)| match (k, r) { (1, Raw::Bytes(f)) => Some(f.to_vec()), _ => None })),
            6 => {
                for (k, r) in read_fields(inner)? {
                    if let (1, Raw::Bytes(svc)) = (k, r) {
                        for (k2, r2) in read_fields(svc)? {
                            if let (1, Raw::Bytes(name)) = (k2, r2) {
                                services.push(String::from_utf8_lossy(name).to_string());
                            }
                        }
                    }
                }
            }
            7 => {
                let msg = read_fields(inner)?.into_iter().find_map(|(k, r)| match (k, r) { (2, Raw::Bytes(m)) => Some(String::from_utf8_lossy(m).to_string()), _ => None }).unwrap_or_default();
                return Err(format!("reflection: {msg}"));
            }
            _ => {}
        }
    }
    Ok((services, files))
}

fn text(r: &Raw) -> String {
    match r {
        Raw::Bytes(b) => String::from_utf8_lossy(b).to_string(),
        _ => String::new(),
    }
}

fn int(r: &Raw) -> u64 {
    match r {
        Raw::Varint(v) => *v,
        _ => 0,
    }
}

impl Schema {
    /// Build a schema from FileDescriptorProto bytes (what reflection sends).
    pub fn from_descriptors(files: &[Vec<u8>]) -> Result<Schema, String> {
        let mut s = Schema::parse(&[])?; // the well-known types
        for f in files {
            let fields = read_fields(f)?;
            let package = fields.iter().find(|(n, _)| *n == 2).map(|(_, r)| text(r)).unwrap_or_default();
            for (n, r) in &fields {
                let Raw::Bytes(b) = r else { continue };
                match n {
                    4 => s.desc_message(&package, b)?,
                    5 => s.desc_enum(&package, b)?,
                    6 => s.desc_service(&package, b)?,
                    _ => {}
                }
            }
        }
        Ok(s)
    }

    fn desc_message(&mut self, scope: &str, b: &[u8]) -> Result<(), String> {
        let fields = read_fields(b)?;
        let name = P::full(scope, &fields.iter().find(|(n, _)| *n == 1).map(|(_, r)| text(r)).unwrap_or_default());
        let oneofs: Vec<String> = fields.iter().filter(|(n, _)| *n == 8).map(|(_, r)| match r { Raw::Bytes(o) => read_fields(o).ok().and_then(|f| f.iter().find(|(k, _)| *k == 1).map(|(_, r)| text(r))).unwrap_or_default(), _ => String::new() }).collect();
        let mut map_entries: BTreeMap<String, (Kind, Kind)> = BTreeMap::new();
        for (n, r) in &fields {
            let Raw::Bytes(inner) = r else { continue };
            match n {
                3 => {
                    // nested; a map's entry type is a nested message with options.map_entry
                    let nf = read_fields(inner)?;
                    let is_map = nf.iter().any(|(k, r)| *k == 7 && matches!(r, Raw::Bytes(o) if read_fields(o).map(|x| x.iter().any(|(k, r)| *k == 7 && int(r) == 1)).unwrap_or(false)));
                    self.desc_message(&name, inner)?;
                    if is_map {
                        let nname = P::full(&name, &nf.iter().find(|(k, _)| *k == 1).map(|(_, r)| text(r)).unwrap_or_default());
                        if let Some(m) = self.messages.get(&nname) {
                            if let (Some(k), Some(v)) = (m.fields.iter().find(|f| f.number == 1), m.fields.iter().find(|f| f.number == 2)) {
                                map_entries.insert(nname.clone(), (k.kind.clone(), v.kind.clone()));
                            }
                        }
                    }
                }
                4 => self.desc_enum(&name, inner)?,
                _ => {}
            }
        }
        let mut m = Message::default();
        for (n, r) in &fields {
            let (2, Raw::Bytes(fb)) = (n, r) else { continue };
            let ff = read_fields(fb)?;
            let get = |k: u32| ff.iter().find(|(n, _)| *n == k).map(|(_, r)| r);
            let fname = get(1).map(text).unwrap_or_default();
            let ty = get(5).map(int).unwrap_or(0);
            let tname = get(6).map(text).unwrap_or_default().trim_start_matches('.').to_string();
            let mut kind = match ty {
                1 => Kind::Double,
                2 => Kind::Float,
                3 => Kind::Int64,
                4 => Kind::Uint64,
                5 => Kind::Int32,
                6 => Kind::Fixed64,
                7 => Kind::Fixed32,
                8 => Kind::Bool,
                9 => Kind::String,
                12 => Kind::Bytes,
                13 => Kind::Uint32,
                15 => Kind::Sfixed32,
                16 => Kind::Sfixed64,
                17 => Kind::Sint32,
                18 => Kind::Sint64,
                _ => Kind::Named(tname.clone()),
            };
            let mut repeated = get(4).map(int) == Some(3);
            if let Some((k, v)) = map_entries.get(&tname) {
                kind = Kind::Map(Box::new(k.clone()), Box::new(v.clone()));
                repeated = false;
            }
            let json_name = get(10).map(text).filter(|s| !s.is_empty()).unwrap_or_else(|| camel(&fname));
            // proto3 "optional" is a synthetic oneof: keep it as a plain field
            let oneof = get(9).map(int).and_then(|i| oneofs.get(i as usize)).filter(|o| !o.starts_with('_')).cloned();
            m.fields.push(Field { name: fname, json_name, number: get(3).map(int).unwrap_or(0) as u32, kind, repeated, oneof });
        }
        self.messages.insert(name, m);
        Ok(())
    }

    fn desc_enum(&mut self, scope: &str, b: &[u8]) -> Result<(), String> {
        let fields = read_fields(b)?;
        let name = P::full(scope, &fields.iter().find(|(n, _)| *n == 1).map(|(_, r)| text(r)).unwrap_or_default());
        let mut vals = vec![];
        for (n, r) in &fields {
            if let (2, Raw::Bytes(v)) = (n, r) {
                let vf = read_fields(v)?;
                let nm = vf.iter().find(|(k, _)| *k == 1).map(|(_, r)| text(r)).unwrap_or_default();
                let num = vf.iter().find(|(k, _)| *k == 2).map(|(_, r)| int(r) as i32).unwrap_or(0);
                vals.push((nm, num));
            }
        }
        self.enums.insert(name, vals);
        Ok(())
    }

    fn desc_service(&mut self, scope: &str, b: &[u8]) -> Result<(), String> {
        let fields = read_fields(b)?;
        let name = P::full(scope, &fields.iter().find(|(n, _)| *n == 1).map(|(_, r)| text(r)).unwrap_or_default());
        let mut methods = vec![];
        for (n, r) in &fields {
            if let (2, Raw::Bytes(mb)) = (n, r) {
                let mf = read_fields(mb)?;
                let get = |k: u32| mf.iter().find(|(n, _)| *n == k).map(|(_, r)| r);
                methods.push(Method {
                    name: get(1).map(text).unwrap_or_default(),
                    input: get(2).map(text).unwrap_or_default().trim_start_matches('.').to_string(),
                    output: get(3).map(text).unwrap_or_default().trim_start_matches('.').to_string(),
                    client_streaming: get(5).map(int) == Some(1),
                    server_streaming: get(6).map(int) == Some(1),
                });
            }
        }
        if !self.services.iter().any(|s| s.name == name) {
            self.services.push(Service { name, methods });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"
        syntax = "proto3";
        package shop.v1;
        import "google/protobuf/timestamp.proto";
        // a comment
        message Item {
            string id = 1;
            int64 price_cents = 2 [json_name = "priceCents"];
            repeated int32 sizes = 3;
            Kind kind = 4;
            map<string, string> labels = 5;
            google.protobuf.Timestamp created = 6;
            oneof extra { string note = 7; bool gift = 8; }
            sint32 delta = 9;
            bytes blob = 10;
            enum Kind { KIND_UNSPECIFIED = 0; BOOK = 1; }
            message Tag { string name = 1; }
            repeated Tag tags = 11;
            double weight = 12;
        }
        message GetItem { string id = 1; }
        service Shop {
            rpc Get (GetItem) returns (Item);
            rpc Watch (GetItem) returns (stream Item) {}
            rpc Upload (stream Item) returns (GetItem);
        }
    "#;

    #[test]
    fn parses() {
        let s = Schema::parse(&[SRC]).unwrap();
        assert_eq!(s.method_names(), ["shop.v1.Shop/Get", "shop.v1.Shop/Watch", "shop.v1.Shop/Upload"]);
        let w = s.method("shop.v1.Shop/Watch").unwrap();
        assert!(w.server_streaming && !w.client_streaming);
        assert_eq!(w.input, "shop.v1.GetItem");
        let item = &s.messages["shop.v1.Item"];
        assert_eq!(item.fields.iter().find(|f| f.name == "kind").unwrap().kind, Kind::Named("shop.v1.Item.Kind".into()));
        assert_eq!(item.fields.iter().find(|f| f.name == "created").unwrap().kind, Kind::Named("google.protobuf.Timestamp".into()));
        assert_eq!(item.fields.iter().find(|f| f.name == "note").unwrap().oneof.as_deref(), Some("extra"));
        assert!(Schema::parse(&["message A { Missing m = 1; }"]).unwrap_err().contains("Missing"));
        assert!(Schema::parse(&["message A { string a = ; }"]).unwrap_err().starts_with("line 1"));
    }

    #[test]
    fn round_trip() {
        let s = Schema::parse(&[SRC]).unwrap();
        let v = json!({
            "id": "a1", "priceCents": "1999", "sizes": [1, 2, 300], "kind": "BOOK", "labels": {"color": "red"},
            "created": "2024-01-31T10:00:00.5Z", "note": "hi", "delta": -5, "blob": "aGk=", "tags": [{"name": "x"}], "weight": 1.25
        });
        let bytes = s.encode("shop.v1.Item", &v).unwrap();
        let back = s.decode("shop.v1.Item", &bytes).unwrap();
        assert_eq!(back["id"], "a1");
        assert_eq!(back["price_cents"], "1999");
        assert_eq!(back["sizes"], json!([1, 2, 300]));
        assert_eq!(back["kind"], "BOOK");
        assert_eq!(back["labels"], json!({"color": "red"}));
        assert_eq!(back["created"], "2024-01-31T10:00:00.5Z");
        assert_eq!(back["note"], "hi");
        assert!(back.get("gift").is_none());
        assert_eq!(back["delta"], -5);
        assert_eq!(back["blob"], "aGk=");
        assert_eq!(back["tags"], json!([{"name": "x"}]));
        assert_eq!(back["weight"], 1.25);
        // known bytes: field 1 "a1"
        assert_eq!(s.encode("shop.v1.GetItem", &json!({"id": "a1"})).unwrap(), [0x0a, 2, b'a', b'1']);
        assert!(s.encode("shop.v1.GetItem", &json!({"nope": 1})).unwrap_err().contains("nope"));
        assert!(s.encode("shop.v1.Item", &json!({"kind": "CD"})).is_err());
        // defaults appear for fields not sent
        assert_eq!(s.decode("shop.v1.Item", &[]).unwrap()["kind"], "KIND_UNSPECIFIED");
        let ex = s.example("shop.v1.Item");
        assert!(s.encode("shop.v1.Item", &ex).is_ok(), "{ex}");
    }

    #[test]
    fn times_and_frames() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some((0, 0)));
        assert_eq!(parse_rfc3339("2024-02-29T12:30:00+05:30"), Some((1709190000, 0)));
        assert_eq!(fmt_rfc3339(1709190000, 0), "2024-02-29T07:00:00Z");
        assert_eq!(unframe(&frame(b"abc")).unwrap(), vec![b"abc".to_vec()]);
        let two = [frame(b"x"), frame(b"")].concat();
        assert_eq!(unframe(&two).unwrap().len(), 2);
    }

    #[test]
    fn descriptors() {
        // FileDescriptorProto { package "p", message_type { name "M", field { name "a" number 1 label 1 type 9 } },
        //   service { name "S", method { name "Do" input_type ".p.M" output_type ".p.M" server_streaming true } } }
        let mut field = vec![];
        put_len(&mut field, 1, b"a");
        put_tag(&mut field, 3, 0);
        put_varint(&mut field, 1);
        put_tag(&mut field, 4, 0);
        put_varint(&mut field, 1);
        put_tag(&mut field, 5, 0);
        put_varint(&mut field, 9);
        let mut msg = vec![];
        put_len(&mut msg, 1, b"M");
        put_len(&mut msg, 2, &field);
        let mut method = vec![];
        put_len(&mut method, 1, b"Do");
        put_len(&mut method, 2, b".p.M");
        put_len(&mut method, 3, b".p.M");
        put_tag(&mut method, 6, 0);
        put_varint(&mut method, 1);
        let mut svc = vec![];
        put_len(&mut svc, 1, b"S");
        put_len(&mut svc, 2, &method);
        let mut file = vec![];
        put_len(&mut file, 2, b"p");
        put_len(&mut file, 4, &msg);
        put_len(&mut file, 6, &svc);
        let s = Schema::from_descriptors(&[file]).unwrap();
        assert_eq!(s.method_names(), ["p.S/Do"]);
        assert!(s.method("p.S/Do").unwrap().server_streaming);
        assert_eq!(s.decode("p.M", &s.encode("p.M", &json!({"a": "z"})).unwrap()).unwrap(), json!({"a": "z"}));
        // a reflection answer listing services
        let mut name = vec![];
        put_len(&mut name, 1, b"p.S");
        let mut list = vec![];
        put_len(&mut list, 1, &name);
        let mut resp = vec![];
        put_len(&mut resp, 6, &list);
        assert_eq!(reflection_response(&resp).unwrap().0, ["p.S"]);
    }
}
