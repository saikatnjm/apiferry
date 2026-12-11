// Apiferry Native script sandbox: Postman's `pm` API on QuickJS. Adapted from
// crates/web/assets/sandbox.js (the spec). Evaluates to a factory: Rust calls it with the host
// functions and the input JSON and gets a control object back; nothing is left on globalThis
// except what Postman scripts expect (atob, btoa, setTimeout, CryptoJS, ...).
(function (host, inputJson) {
"use strict";
var input = JSON.parse(inputJson);
var out = { tests: [], logs: [], vars: { environment: {}, collection: {}, globals: {}, local: {}, vault: {} }, request: null, errors: [] };
var pending = [], done = false;
var G = globalThis;

// ---------- Handlebars subset for pm.visualizer ----------
function hbs(tpl, data) {
  var re = /\{\{(\{?)([\s\S]*?)\}?\}\}/g, pos = 0, m, root = { kids: [] }, stack = [root];
  while ((m = re.exec(tpl))) {
    var top = stack[stack.length - 1], cur = top.inElse ? top.alt : top.kids;
    if (m.index > pos) cur.push({ t: "text", v: tpl.slice(pos, m.index) });
    pos = re.lastIndex;
    var body = m[2].replace(/^~|~$/g, "").trim();
    if (body.charAt(0) === "!") continue;
    if (body.charAt(0) === "#") {
      var sp = body.slice(1).split(/\s+/), node = { t: sp[0], arg: sp.slice(1).join(" "), kids: [], alt: [] };
      cur.push(node); stack.push(node);
    } else if (body.charAt(0) === "/") {
      if (stack.length < 2) throw new Error("unexpected {{" + body + "}}");
      stack.pop();
    } else if (body === "else" && stack.length > 1) top.inElse = true;
    else cur.push({ t: m[1] ? "raw" : "var", v: body });
  }
  if (stack.length > 1) throw new Error("{{#" + stack[stack.length - 1].t + "}} is not closed");
  if (pos < tpl.length) stack[0].kids.push({ t: "text", v: tpl.slice(pos) });
  function esc(x) { return String(x).replace(/[&<>"'`=]/g, function (c) { return "&#" + c.charCodeAt(0) + ";"; }); }
  function look(path, ctx) {
    if (path === "this" || path === ".") return ctx.v;
    if (path.charAt(0) === "@") return ctx.meta[path.slice(1)];
    if (/^".*"$|^'.*'$/.test(path)) return path.slice(1, -1);
    if (/^-?\d+(\.\d+)?$/.test(path)) return Number(path);
    while (path.indexOf("../") === 0) { ctx = ctx.up || ctx; path = path.slice(3); }
    var parts = path.replace(/^this\./, "").split(/\.|\//), v = ctx.v;
    for (var i = 0; i < parts.length; i++) { if (v === undefined || v === null) return undefined; v = v[parts[i].replace(/^\[|\]$/g, "")]; }
    return v;
  }
  function truthy(v) { return Array.isArray(v) ? v.length > 0 : !!v; }
  function show(v) { return v === undefined || v === null ? "" : typeof v === "object" ? JSON.stringify(v) : String(v); }
  function walk(list, ctx) {
    var o = "";
    list.forEach(function (n) {
      if (n.t === "text") o += n.v;
      else if (n.t === "var") o += esc(show(look(n.v, ctx)));
      else if (n.t === "raw") o += show(look(n.v, ctx));
      else {
        var v = look(n.arg, ctx);
        if (n.t === "each") {
          var keys = v && typeof v === "object" ? Object.keys(v) : [];
          if (!keys.length) { o += walk(n.alt, ctx); return; }
          keys.forEach(function (k, i) {
            o += walk(n.kids, { v: v[k], up: ctx, meta: { index: Array.isArray(v) ? i : k, key: k, first: i === 0, last: i === keys.length - 1 } });
          });
        } else if (n.t === "if") o += walk(truthy(v) ? n.kids : n.alt, ctx);
        else if (n.t === "unless") o += walk(truthy(v) ? n.alt : n.kids, ctx);
        else if (n.t === "with") o += truthy(v) ? walk(n.kids, { v: v, up: ctx, meta: ctx.meta }) : walk(n.alt, ctx);
        else throw new Error("the {{#" + n.t + "}} helper isn't available");
      }
    });
    return o;
  }
  return walk(root.kids, { v: data, up: null, meta: {} });
}

// ---------- variables ----------
function has(o, k) { return Object.prototype.hasOwnProperty.call(o, k); }
function str(v) { return v === undefined || v === null ? "" : typeof v === "object" ? JSON.stringify(v) : String(v); }
function Scope(name, values, track) {
  var m = Object.assign({}, values || {});
  var changes = track ? out.vars[name] : null;
  var api = {
    get: function (k) { return has(m, k) ? m[k] : undefined; },
    has: function (k) { return has(m, k); },
    set: function (k, v) { k = String(k); v = str(v); m[k] = v; if (changes) changes[k] = v; },
    unset: function (k) { k = String(k); delete m[k]; if (changes) changes[k] = null; },
    clear: function () { Object.keys(m).forEach(api.unset); },
    toObject: function () { return Object.assign({}, m); },
    replaceIn: function (t) { return replaceIn(t); },
    name: name,
  };
  return api;
}
var v = input.vars;
var environment = Scope("environment", v.environment, true);
var collectionVariables = Scope("collection", v.collection, true);
var globals = Scope("globals", v.globals, true);
var local = Scope("local", v.local, true);
var iterationData = Scope("data", v.data, false);
var vaultScope = Scope("vault", v.vault, true);
var vault = {
  get: function (k) { return Promise.resolve(vaultScope.get(String(k))); },
  set: function (k, val) { vaultScope.set(k, val); return Promise.resolve(); },
  unset: function (k) { vaultScope.unset(k); return Promise.resolve(); },
};
function lookup(k) {
  if (k.indexOf("vault:") === 0) return vaultScope.get(k.slice(6));
  var scopes = [local, iterationData, environment, collectionVariables, globals];
  for (var i = 0; i < scopes.length; i++) if (scopes[i].has(k)) return scopes[i].get(k);
  return k.charAt(0) === "$" ? host.dyn(k) : undefined;
}
function replaceIn(t) {
  if (typeof t !== "string") return t;
  for (var depth = 0; depth < 5 && /\{\{[^{}]+\}\}/.test(t); depth++) {
    t = t.replace(/\{\{([^{}]+)\}\}/g, function (all, k) { var x = lookup(k.trim()); return x === undefined ? all : str(x); });
  }
  return t;
}
var variables = Object.assign(Scope("local", {}, false), {
  get: lookup,
  has: function (k) { return lookup(k) !== undefined; },
  set: local.set, unset: local.unset,
  toObject: function () { return Object.assign({}, globals.toObject(), collectionVariables.toObject(), environment.toObject(), iterationData.toObject(), local.toObject()); },
  replaceIn: replaceIn,
});

// ---------- console ----------
function fmt(a) {
  if (typeof a === "string") return a;
  if (a === undefined) return "undefined";
  if (typeof a === "function") return "[Function" + (a.name ? ": " + a.name : "") + "]";
  if (a instanceof Error) return a.name + ": " + a.message;
  if (a && a._isList) return fmt(a.toObject());
  try { var s = JSON.stringify(a, null, 2); return s === undefined ? String(a) : s; } catch (e) { return String(a); }
}
function logger(level) {
  return function () { if (out.logs.length < 500) out.logs.push({ level: level, text: Array.prototype.map.call(arguments, fmt).join(" ").slice(0, 20000) }); };
}
var timers0 = {};
var con = {
  log: logger("log"), info: logger("info"), warn: logger("warn"), error: logger("error"), debug: logger("debug"), trace: logger("log"),
  clear: function () {}, table: logger("log"),
  time: function (l) { timers0[l || "default"] = Date.now(); },
  timeEnd: function (l) { l = l || "default"; if (has(timers0, l)) { con.log(l + ": " + (Date.now() - timers0[l]) + " ms"); delete timers0[l]; } },
};

// ---------- property lists (headers, query, form fields) ----------
var reqChanged = false;
function changed() { reqChanged = true; }
function List(list, ci, onChange) {
  var items = (list || []).map(function (h) { return { key: String(h.key), value: h.value === undefined ? null : h.value, disabled: !!h.disabled }; });
  var norm = function (k) { k = String(k); return ci ? k.toLowerCase() : k; };
  var live = function () { return items.filter(function (h) { return !h.disabled; }); };
  var find = function (k) { k = norm(k); return live().filter(function (h) { return norm(h.key) === k; })[0]; };
  var touch = function () { if (onChange) onChange(); };
  var pair = function (h) {
    if (typeof h === "string") { var i = h.indexOf(":"); return { key: h.slice(0, i < 0 ? h.length : i).trim(), value: i < 0 ? "" : h.slice(i + 1).trim() }; }
    return { key: String(h.key), value: h.value === undefined || h.value === null ? "" : String(h.value), disabled: !!h.disabled };
  };
  var l = {
    _isList: true,
    get: function (k) { var h = find(k); return h ? h.value : undefined; },
    one: function (k) { return find(k); },
    has: function (k, val) { var h = find(k); return !!h && (val === undefined || h.value === val); },
    add: function (h) { items.push(pair(h)); touch(); },
    append: function (h) { l.add(h); },
    upsert: function (h) { h = pair(h); var x = find(h.key); if (x) { x.value = h.value; touch(); } else l.add(h); },
    remove: function (k) {
      var f = typeof k === "function" ? k : function (h) { return norm(h.key) === norm(k); };
      items = items.filter(function (h) { return !f(h); }); touch();
    },
    clear: function () { items = []; touch(); },
    populate: function (arr) { (arr || []).forEach(function (h) { items.push(pair(h)); }); touch(); },
    repopulate: function (arr) { items = []; l.populate(arr); },
    toObject: function () { var o = {}; live().forEach(function (h) { o[h.key] = h.value; }); return o; },
    each: function (f) { live().forEach(f); },
    map: function (f) { return live().map(f); },
    filter: function (f) { return live().filter(f); },
    find: function (f) { return live().filter(f)[0]; },
    all: function () { return items.slice(); },
    count: function () { return live().length; },
    idx: function (i) { return items[i]; },
    toJSON: function () { return items.map(function (h) { return { key: h.key, value: h.value }; }); },
    toString: function () { return live().map(function (h) { return h.key + ": " + h.value; }).join("\n"); },
    _items: function () { return items; },
  };
  return l;
}

// ---------- URLs (no URL class in QuickJS: a small lossless parser) ----------
function Url(raw, onChange) {
  var u = { _isUrl: true };
  function parse(s) {
    s = String(s);
    var m = /^(?:([a-zA-Z][\w+.-]*):\/\/)?([^\/?#]*)([^?#]*)(?:\?([^#]*))?(?:#([\s\S]*))?$/.exec(s) || [];
    var hp = m[2] || "", port = "";
    var pm2 = /^(.*?):(\d+|\{\{[^{}]*\}\})$/.exec(hp);
    if (pm2) { hp = pm2[1]; port = pm2[2]; }
    u.protocol = m[1] || undefined;
    u.host = hp ? hp.split(".") : [];
    u.port = port || undefined;
    u.path = m[3] ? m[3].replace(/^\//, "").split("/") : [];
    u.hash = m[5] === undefined ? undefined : m[5];
    var q = m[4] === undefined || m[4] === "" ? [] : m[4].split("&").map(function (p) {
      var i = p.indexOf("="); return i < 0 ? { key: p, value: null } : { key: p.slice(0, i), value: p.slice(i + 1) };
    });
    u.query = List(q, false, onChange);
    u._raw = s; u._snap = build();
  }
  // variables are filled in first, so "{{base}}/x" has the host of {{base}}
  var resolved = function () { return u._raw.indexOf("{{") < 0 && u.toString() === u._raw ? u : Url(replaceIn(u.toString())); };
  u.getHost = function () { return resolved().host.join("."); };
  u.getPath = function (unresolved) { return "/" + (unresolved ? u : resolved()).path.join("/"); };
  u.getQueryString = function () {
    return u.query.filter(function () { return true; }).map(function (h) { return h.value === null ? h.key : h.key + "=" + h.value; }).join("&");
  };
  u.getPathWithQuery = function () { var q = u.getQueryString(); return u.getPath() + (q ? "?" + q : ""); };
  u.getRemote = function () { var x = resolved(); return x.host.join(".") + (x.port ? ":" + x.port : ""); };
  function build() {
    var q = u.getQueryString();
    return (u.protocol ? u.protocol + "://" : "") + u.host.join(".") + (u.port ? ":" + u.port : "") +
      (u.path.length ? "/" + u.path.join("/") : "") + (q ? "?" + q : "") + (u.hash !== undefined ? "#" + u.hash : "");
  }
  // the original text while nothing changed (lossless for odd URLs), else rebuilt from the parts
  u.toString = function () { var b = build(); return b === u._snap ? u._raw : b; };
  u.getRaw = u.toString;
  u.toJSON = u.toString;
  u.update = function (s) { parse(s); if (onChange) onChange(); };
  u.addQueryParams = function (ps) { (Array.isArray(ps) ? ps : [ps]).forEach(function (p) { u.query.add(p); }); };
  u.removeQueryParams = function (ps) { (Array.isArray(ps) ? ps : [ps]).forEach(function (p) { u.query.remove(typeof p === "string" ? p : p.key); }); };
  parse(raw);
  return u;
}

// ---------- request ----------
var r = input.request;
var reqUrl = Url(r.url || "", changed);
var reqMethod = r.method || "GET";
var reqHeaders = List((r.headers || []).map(function (h) { return { key: h[0], value: h[1] }; }), true, changed);
function Body(b) {
  b = b || { mode: "none" };
  var body = {
    mode: b.mode || "none",
    raw: b.raw,
    urlencoded: List(b.urlencoded || [], false, changed),
    formdata: List(b.formdata || [], false, changed),
  };
  Object.defineProperties(body, {
    update: { value: function (x) {
      if (typeof x === "string") { body.mode = "raw"; body.raw = x; }
      else if (x && x.mode) { body.mode = x.mode; if (x.raw !== undefined) body.raw = String(x.raw); if (x.urlencoded) body.urlencoded = List(x.urlencoded, false, changed); if (x.formdata) body.formdata = List(x.formdata, false, changed); }
      changed();
    } },
    isEmpty: { value: function () { return body.mode === "none" || (body.mode === "raw" && !body.raw) || (body.mode === "urlencoded" && !body.urlencoded.count()) || (body.mode === "formdata" && !body.formdata.count()); } },
    toString: { value: function () { return body.mode === "raw" ? String(body.raw || "") : body.mode === "urlencoded" ? body.urlencoded.map(function (h) { return encodeURIComponent(h.key) + "=" + encodeURIComponent(h.value); }).join("&") : ""; } },
    toJSON: { value: function () { return { mode: body.mode, raw: body.raw, urlencoded: body.urlencoded.toJSON(), formdata: body.formdata.toJSON() }; } },
  });
  return body;
}
var reqBody = Body(r.body);
var bodyBefore = JSON.stringify(reqBody);
var request = {
  get url() { return reqUrl; },
  set url(s) { reqUrl.update(typeof s === "string" ? s : String(s)); },
  get method() { return reqMethod; },
  set method(m) { reqMethod = String(m).toUpperCase(); changed(); },
  get headers() { return reqHeaders; },
  get body() { return reqBody; },
  set body(b) { reqBody = Body(typeof b === "string" ? { mode: "raw", raw: b } : b); changed(); },
  addHeader: function (h) { reqHeaders.add(h); },
  removeHeader: function (k) { reqHeaders.remove(typeof k === "string" ? k : k.key); },
  upsertHeader: function (h) { reqHeaders.upsert(h); },
  getHeaders: function () { return reqHeaders.toObject(); },
  name: input.info.requestName || "",
  id: input.info.requestId || "",
  toJSON: function () { return { url: reqUrl.toString(), method: reqMethod, header: reqHeaders.toJSON(), body: reqBody.toJSON() }; },
};

// ---------- assertions (a chai subset, plus Postman's response assertions) ----------
function AssertionError(msg) { this.name = "AssertionError"; this.message = msg; }
AssertionError.prototype = Object.create(Error.prototype);
AssertionError.prototype.constructor = AssertionError;
function deepEq(a, b) {
  if (a === b) return true;
  if (typeof a !== "object" || typeof b !== "object" || a === null || b === null) return a !== a && b !== b;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  var ka = Object.keys(a), kb = Object.keys(b);
  if (ka.length !== kb.length) return false;
  return ka.every(function (k) { return has(b, k) && deepEq(a[k], b[k]); });
}
function typeOf(x) { return x === null ? "null" : Array.isArray(x) ? "array" : x instanceof RegExp ? "regexp" : x instanceof Date ? "date" : typeof x; }
function show(x) { return typeof x === "string" ? "'" + x + "'" : x && x._isResponse ? "response" : fmt(x).replace(/\n\s*/g, " "); }
function getPath(o, path) {
  return String(path).replace(/\[(\d+)\]/g, ".$1").split(".").filter(Boolean).reduce(function (x, k) { return x == null ? undefined : x[k]; }, o);
}
// JSON Schema subset for to.have.jsonSchema
function schemaErr(s, x, at) {
  if (!s || typeof s !== "object") return null;
  var t = typeOf(x);
  if (s.type) {
    var ts = Array.isArray(s.type) ? s.type : [s.type];
    var ok = ts.some(function (w) { return w === t || (w === "integer" && t === "number" && x % 1 === 0) || (w === "number" && t === "number"); });
    if (!ok) return at + " should be " + ts.join(" or ") + " but is " + t;
  }
  if (s.enum && !s.enum.some(function (e) { return deepEq(e, x); })) return at + " should be one of " + JSON.stringify(s.enum);
  if (has(s, "const") && !deepEq(s.const, x)) return at + " should be " + JSON.stringify(s.const);
  if (t === "number") {
    if (s.minimum !== undefined && x < s.minimum) return at + " should be >= " + s.minimum;
    if (s.maximum !== undefined && x > s.maximum) return at + " should be <= " + s.maximum;
  }
  if (t === "string") {
    if (s.minLength !== undefined && x.length < s.minLength) return at + " should have at least " + s.minLength + " characters";
    if (s.maxLength !== undefined && x.length > s.maxLength) return at + " should have at most " + s.maxLength + " characters";
    if (s.pattern && !new RegExp(s.pattern).test(x)) return at + " should match " + s.pattern;
  }
  if (t === "array") {
    if (s.minItems !== undefined && x.length < s.minItems) return at + " should have at least " + s.minItems + " items";
    if (s.maxItems !== undefined && x.length > s.maxItems) return at + " should have at most " + s.maxItems + " items";
    if (s.items) for (var i = 0; i < x.length; i++) { var e = schemaErr(s.items, x[i], at + "[" + i + "]"); if (e) return e; }
  }
  if (t === "object") {
    var req = s.required || [];
    for (var j = 0; j < req.length; j++) if (!has(x, req[j])) return at + " should have required property '" + req[j] + "'";
    var props = s.properties || {};
    for (var k in x) if (has(x, k)) {
      if (has(props, k)) { var e2 = schemaErr(props[k], x[k], at + "." + k); if (e2) return e2; }
      else if (s.additionalProperties === false) return at + " should not have additional property '" + k + "'";
      else if (s.additionalProperties && typeof s.additionalProperties === "object") { var e3 = schemaErr(s.additionalProperties, x[k], at + "." + k); if (e3) return e3; }
    }
  }
  var subs = ["allOf", "anyOf", "oneOf"];
  for (var n = 0; n < subs.length; n++) if (Array.isArray(s[subs[n]])) {
    var errs = s[subs[n]].map(function (sub) { return schemaErr(sub, x, at); }), good = errs.filter(function (e) { return !e; }).length;
    if (subs[n] === "allOf" && good < errs.length) return errs.filter(Boolean)[0];
    if (subs[n] === "anyOf" && !good) return errs[0];
    if (subs[n] === "oneOf" && good !== 1) return at + " should match exactly one schema in oneOf";
  }
  return null;
}

function expect(actual, note) { return new Assertion(actual, note); }
expect.fail = function (msg) { throw new AssertionError(msg || "expect.fail()"); };
function Assertion(actual, note) { this._a = actual; this._not = false; this._deep = false; this._any = false; this._note = note; }
var A = Assertion.prototype;
["to", "be", "been", "is", "that", "which", "and", "has", "have", "with", "at", "of", "same", "does", "still", "also", "but", "own"].forEach(function (w) {
  Object.defineProperty(A, w, { get: function () { return this; } });
});
Object.defineProperty(A, "not", { get: function () { this._not = !this._not; return this; } });
Object.defineProperty(A, "deep", { get: function () { this._deep = true; return this; } });
Object.defineProperty(A, "nested", { get: function () { this._deep = true; return this; } });
Object.defineProperty(A, "any", { get: function () { this._any = true; return this; } });
Object.defineProperty(A, "all", { get: function () { this._any = false; return this; } });
A._check = function (ok, msg, negMsg) {
  if (this._not ? ok : !ok) throw new AssertionError((this._note ? this._note + ": " : "") + (this._not ? negMsg : msg));
  return this;
};
A.equal = A.equals = A.eq = function (b) {
  var ok = this._deep ? deepEq(this._a, b) : this._a === b;
  return this._check(ok, "expected " + show(this._a) + " to " + (this._deep ? "deeply " : "") + "equal " + show(b), "expected " + show(this._a) + " to not " + (this._deep ? "deeply " : "") + "equal " + show(b));
};
A.eql = A.eqls = function (b) { return this._check(deepEq(this._a, b), "expected " + show(this._a) + " to deeply equal " + show(b), "expected " + show(this._a) + " to not deeply equal " + show(b)); };
A.above = A.gt = A.greaterThan = function (n) { return this._check(this._a > n, "expected " + show(this._a) + " to be above " + n, "expected " + show(this._a) + " to be at most " + n); };
A.below = A.lt = A.lessThan = function (n) { return this._check(this._a < n, "expected " + show(this._a) + " to be below " + n, "expected " + show(this._a) + " to be at least " + n); };
A.least = A.gte = function (n) { return this._check(this._a >= n, "expected " + show(this._a) + " to be at least " + n, "expected " + show(this._a) + " to be below " + n); };
A.most = A.lte = function (n) { return this._check(this._a <= n, "expected " + show(this._a) + " to be at most " + n, "expected " + show(this._a) + " to be above " + n); };
A.within = function (lo, hi) { return this._check(this._a >= lo && this._a <= hi, "expected " + show(this._a) + " to be within " + lo + ".." + hi, "expected " + show(this._a) + " to not be within " + lo + ".." + hi); };
A.closeTo = A.approximately = function (n, d) { return this._check(Math.abs(this._a - n) <= d, "expected " + show(this._a) + " to be close to " + n + " +/- " + d, "expected " + show(this._a) + " not to be close to " + n + " +/- " + d); };
var includeFn = A.includes = A.contains = function (x) {
  var a = this._a, ok;
  if (typeof a === "string") ok = a.indexOf(x) >= 0;
  else if (Array.isArray(a)) ok = a.some(function (y) { return deepEq(y, x); });
  else if (a && typeof a === "object" && x && typeof x === "object") ok = Object.keys(x).every(function (k) { return deepEq(a[k], x[k]); });
  else if (a && typeof a === "object") ok = x in a;
  else ok = false;
  return this._check(ok, "expected " + show(a) + " to include " + show(x), "expected " + show(a) + " to not include " + show(x));
};
A.string = function (s) { return this._check(String(this._a).indexOf(s) >= 0, "expected " + show(this._a) + " to contain " + show(s), "expected " + show(this._a) + " to not contain " + show(s)); };
A.property = A.ownProperty = A.haveOwnProperty = function (name, val) {
  var a = this._a, has2 = a != null && (this._deep ? getPath(a, name) !== undefined : name in Object(a));
  var got = this._deep ? getPath(a, name) : a != null ? a[name] : undefined;
  if (arguments.length < 2) { this._check(has2, "expected " + show(a) + " to have property '" + name + "'", "expected " + show(a) + " to not have property '" + name + "'"); return new Assertion(got, this._note); }
  return this._check(has2 && deepEq(got, val), "expected " + show(a) + " to have property '" + name + "' of " + show(val) + ", but got " + show(got), "expected " + show(a) + " to not have property '" + name + "' of " + show(val));
};
A.lengthOf = A.length = function (n) { var l = this._a == null ? undefined : this._a.length; return this._check(l === n, "expected " + show(this._a) + " to have a length of " + n + " but got " + l, "expected " + show(this._a) + " to not have a length of " + n); };
A.match = A.matches = function (re) { return this._check(re.test(String(this._a)), "expected " + show(this._a) + " to match " + re, "expected " + show(this._a) + " not to match " + re); };
A.oneOf = function (list) { var a = this._a; return this._check(list.some(function (x) { return deepEq(x, a); }), "expected " + show(a) + " to be one of " + show(list), "expected " + show(a) + " to not be one of " + show(list)); };
A.a = A.an = function (t) { var got = typeOf(this._a); t = String(t).toLowerCase(); return this._check(got === t, "expected " + show(this._a) + " to be a" + (/^[aeiou]/.test(t) ? "n " : " ") + t, "expected " + show(this._a) + " not to be a" + (/^[aeiou]/.test(t) ? "n " : " ") + t); };
A.keys = A.key = function () {
  var want = Array.prototype.concat.apply([], Array.prototype.map.call(arguments, function (x) { return x && typeof x === "object" && !Array.isArray(x) ? Object.keys(x) : x; }));
  var a = Object(this._a || {}), any = this._any;
  var ok = any ? want.some(function (k) { return k in a; }) : want.every(function (k) { return k in a; }) && (this._not || Object.keys(a).length === want.length || this._containsKeys);
  return this._check(ok, "expected " + show(this._a) + " to have " + (any ? "any of " : "") + "keys " + show(want), "expected " + show(this._a) + " to not have keys " + show(want));
};
A.members = function (list) { var a = this._a || []; return this._check(list.every(function (x) { return a.some(function (y) { return deepEq(x, y); }); }), "expected " + show(a) + " to have members " + show(list), "expected " + show(a) + " to not have members " + show(list)); };
A.instanceOf = A.instanceof = function (C) { return this._check(this._a instanceof C, "expected " + show(this._a) + " to be an instance of " + (C && C.name), "expected " + show(this._a) + " not to be an instance of " + (C && C.name)); };
A.satisfy = A.satisfies = function (f) { return this._check(!!f(this._a), "expected " + show(this._a) + " to satisfy the condition", "expected " + show(this._a) + " to not satisfy the condition"); };
A.throw = A.throws = A.Throw = function (want) {
  var threw = false, err;
  try { this._a(); } catch (e) { threw = true; err = e; }
  var ok = threw && (want === undefined || (typeof want === "string" ? String(err && err.message).indexOf(want) >= 0 : want instanceof RegExp ? want.test(String(err && err.message)) : typeof want === "function" ? err instanceof want : true));
  return this._check(ok, "expected function to throw" + (want !== undefined ? " " + show(want) : ""), "expected function not to throw");
};
// "include.keys" / "contain.keys": the keys need not be all of them
["include", "contain"].forEach(function (w) {
  Object.defineProperty(A, w, { get: function () { var self = this; var f = function (x) { return includeFn.call(self, x); }; Object.setPrototypeOf(f, self); self._containsKeys = true; return f; } });
});
// Postman's response assertions apply when the subject is a response
function resOnly(a, what) { if (!a || !a._isResponse) throw new AssertionError("expected a response for ." + what + "()"); return a; }
A.status = A.statusCode = function (s) {
  var rr = resOnly(this._a, "status");
  if (typeof s === "number") return this._check(rr.code === s, "expected response to have status code " + s + " but got " + rr.code, "expected response to not have status code " + s);
  return this._check(rr.status === s, "expected response to have status reason '" + s + "' but got '" + rr.status + "'", "expected response to not have status reason '" + s + "'");
};
A.statusReason = function (s) { var rr = resOnly(this._a, "statusReason"); return this._check(rr.status === s, "expected response to have status reason '" + s + "' but got '" + rr.status + "'", "expected response to not have status reason '" + s + "'"); };
A.statusCodeClass = function (c) { var rr = resOnly(this._a, "statusCodeClass"); return this._check(Math.floor(rr.code / 100) === c, "expected response code to be " + c + "XX but got " + rr.code, "expected response code to not be " + c + "XX"); };
A.header = function (k, val) {
  var a = this._a;
  if (!a || !a._isResponse) return this.property(k);
  var h = a.headers;
  if (val === undefined) return this._check(h.has(k), "expected response to have header '" + k + "'", "expected response to not have header '" + k + "'");
  return this._check(h.get(k) === val, "expected response to have header '" + k + "' with value '" + val + "' but got '" + h.get(k) + "'", "expected response to not have header '" + k + "' with value '" + val + "'");
};
A.body = function (b) {
  var t = resOnly(this._a, "body").text();
  if (b === undefined) return this._check(t.length > 0, "expected response to have a body", "expected response to not have a body");
  if (b instanceof RegExp) return this._check(b.test(t), "expected response body to match " + b, "expected response body to not match " + b);
  if (typeof b === "object") { var j; try { j = JSON.parse(t); } catch (e) {} return this._check(deepEq(j, b), "expected response body to equal " + show(b), "expected response body to not equal " + show(b)); }
  return this._check(t === b, "expected response body to equal '" + b + "'", "expected response body to not equal '" + b + "'");
};
A.jsonBody = function (path, val) {
  var rr = resOnly(this._a, "jsonBody"), j, ok = true;
  try { j = rr.json(); } catch (e) { ok = false; }
  if (!ok || path === undefined) return this._check(ok, "expected response to have a valid JSON body", "expected response to not have a valid JSON body");
  if (typeof path === "object") return this._check(deepEq(j, path), "expected response JSON to equal " + show(path), "expected response JSON to not equal " + show(path));
  var got = getPath(j, path);
  if (arguments.length < 2) return this._check(got !== undefined, "expected response JSON to have '" + path + "'", "expected response JSON to not have '" + path + "'");
  return this._check(deepEq(got, val), "expected response JSON '" + path + "' to equal " + show(val) + " but got " + show(got), "expected response JSON '" + path + "' to not equal " + show(val));
};
A.jsonSchema = function (schema) {
  var a = this._a, j = a;
  if (a && a._isResponse) { try { j = a.json(); } catch (e) { return this._check(false, "expected response to have a valid JSON body", ""); } }
  var e = schemaErr(schema, j, "data");
  return this._check(!e, "expected data to satisfy schema but found error: " + e, "expected data to not satisfy schema");
};
A.responseTime = function () { return this; };
var flags = {
  true: function (a) { return a === true; }, false: function (a) { return a === false; },
  null: function (a) { return a === null; }, undefined: function (a) { return a === undefined; }, NaN: function (a) { return a !== a; },
  exist: function (a) { return a != null; }, exists: function (a) { return a != null; },
  finite: function (a) { return typeof a === "number" && isFinite(a); },
  empty: function (a) { return a == null ? false : typeof a === "string" || Array.isArray(a) ? a.length === 0 : typeof a === "object" ? Object.keys(a).length === 0 : false; },
};
Object.keys(flags).forEach(function (k) {
  Object.defineProperty(A, k, { get: function () { return this._check(flags[k](this._a), "expected " + show(this._a) + " to be " + k, "expected " + show(this._a) + " to not be " + k); } });
});
// flags that mean something else on a response (Postman's chai plugin)
var resFlags = {
  ok: [function (c) { return c === 200; }, "200"], accepted: [function (c) { return c === 202; }, "202"],
  success: [function (c) { return c >= 200 && c < 300; }, "2XX"], info: [function (c) { return c >= 100 && c < 200; }, "1XX"],
  redirection: [function (c) { return c >= 300 && c < 400; }, "3XX"], clientError: [function (c) { return c >= 400 && c < 500; }, "4XX"],
  serverError: [function (c) { return c >= 500 && c < 600; }, "5XX"], error: [function (c) { return c >= 400; }, "4XX or 5XX"],
  badRequest: [function (c) { return c === 400; }, "400"], unauthorized: [function (c) { return c === 401; }, "401"],
  forbidden: [function (c) { return c === 403; }, "403"], notFound: [function (c) { return c === 404; }, "404"],
  rateLimited: [function (c) { return c === 429; }, "429"],
};
Object.keys(resFlags).forEach(function (k) {
  Object.defineProperty(A, k, { get: function () {
    var a = this._a;
    if (!a || !a._isResponse) {
      if (k === "ok") return this._check(!!a, "expected " + show(a) + " to be truthy", "expected " + show(a) + " to be falsy");
      throw new AssertionError("." + k + " needs a response");
    }
    return this._check(resFlags[k][0](a.code), "expected response code to be " + resFlags[k][1] + " but got " + a.code, "expected response code to not be " + resFlags[k][1] + " but got " + a.code);
  } });
});
Object.defineProperty(A, "json", { get: function () {
  var a = resOnly(this._a, "json"), ok = true; try { a.json(); } catch (e) { ok = false; }
  return this._check(ok, "expected response body to be valid JSON", "expected response body to not be valid JSON");
} });
Object.defineProperty(A, "withBody", { get: function () { return this._check(resOnly(this._a, "withBody").text().length > 0, "expected response to have a body", "expected response to not have a body"); } });
var assert = function (v, m) { if (!v) throw new AssertionError(m || "assertion failed"); };
assert.equal = function (a, b, m) { if (a != b) throw new AssertionError(m || "expected " + show(a) + " to equal " + show(b)); };
assert.strictEqual = function (a, b, m) { if (a !== b) throw new AssertionError(m || "expected " + show(a) + " to equal " + show(b)); };
assert.deepEqual = function (a, b, m) { if (!deepEq(a, b)) throw new AssertionError(m || "expected " + show(a) + " to deeply equal " + show(b)); };
assert.ok = assert.isOk = function (v, m) { assert(v, m); };

// ---------- responses (pm.response and pm.sendRequest's) ----------
function Response(rr) {
  var hs = List((rr.headers || []).map(function (h) { return { key: h[0], value: h[1] }; }), true);
  var parsed, body = rr.body || "";
  var res = {
    _isResponse: true,
    code: rr.code, status: rr.status, responseTime: rr.time, responseSize: rr.size, headers: hs,
    text: function () { return body; },
    json: function () { if (parsed === undefined) parsed = JSON.parse(body); return parsed; },
    reason: function () { return rr.status; },
    size: function () { var h = hs.toString().length; return { body: rr.size, header: h, total: rr.size + h }; },
    toJSON: function () { return { code: rr.code, status: rr.status, header: hs.toJSON(), body: body, responseTime: rr.time }; },
    cookies: Cookies(hs),
  };
  Object.defineProperty(res, "to", { get: function () { return expect(res).to; } });
  Object.defineProperty(res, "stream", { get: function () { return body; } });
  return res;
}
function Cookies(hs) {
  var list = [];
  hs.all().forEach(function (h) {
    if (h.key.toLowerCase() !== "set-cookie") return;
    var parts = String(h.value).split(";"), kv = parts[0], i = kv.indexOf("=");
    if (i < 0) return;
    var c = { name: kv.slice(0, i).trim(), value: kv.slice(i + 1).trim() };
    parts.slice(1).forEach(function (p) {
      var j = p.indexOf("="), k = (j < 0 ? p : p.slice(0, j)).trim().toLowerCase(), val = j < 0 ? true : p.slice(j + 1).trim();
      if (k === "httponly") c.httpOnly = true; else if (k === "secure") c.secure = true; else if (k) c[k] = val;
    });
    list.push(c);
  });
  var find = function (k) { for (var i = list.length - 1; i >= 0; i--) if (list[i].name === k) return list[i]; };
  return {
    get: function (k) { var c = find(k); return c ? c.value : undefined; },
    has: function (k) { return !!find(k); },
    one: function (k) { return find(k); },
    toObject: function () { var o = {}; list.forEach(function (c) { o[c.name] = c.value; }); return o; },
    all: function () { return list.slice(); },
    count: function () { return list.length; },
    each: function (f) { list.forEach(f); },
  };
}
var res = input.response ? Response(input.response) : null;

// ---------- tests ----------
function msgOf(e) { return e && e.message !== undefined ? (e.name && e.name !== "AssertionError" && e.name !== "Error" ? e.name + ": " : "") + e.message : String(e); }
function test(name, fn) {
  var t = { name: String(name), passed: true, error: null, skipped: false };
  out.tests.push(t);
  if (typeof fn !== "function") { t.skipped = true; return pm; }
  var fail = function (e) { t.passed = false; t.error = msgOf(e); };
  try {
    if (fn.length > 0) {
      // done-callback style: the test finishes when done() is called
      var finish;
      pending.push(new Promise(function (ok) { finish = ok; }));
      var p0 = fn(function (err) { if (err) fail(err); finish(); });
      if (p0 && typeof p0.then === "function") p0.then(null, function (e) { fail(e); finish(); });
    } else {
      var p = fn();
      if (p && typeof p.then === "function") pending.push(p.then(null, fail));
    }
  } catch (e) { fail(e); }
  return pm;
}
test.skip = function (name) { out.tests.push({ name: String(name), passed: true, skipped: true, error: null }); return pm; };

// ---------- timers (Rust sleeps until the next one is due) ----------
var timers = [], timerSeq = 0;
function addTimer(fn, ms, args, every) {
  var t = { id: ++timerSeq, fn: fn, due: Date.now() + Math.max(0, +ms || 0), args: args, every: every ? Math.max(1, +ms || 0) : 0 };
  pending.push(new Promise(function (ok) { t.done = ok; }));
  timers.push(t);
  return t.id;
}
function clearTimer(id) { timers = timers.filter(function (t) { if (t.id === id) { t.done(); return false; } return true; }); }
var setTimeout_ = function (fn, ms) { return addTimer(fn, ms, Array.prototype.slice.call(arguments, 2), false); };
var setInterval_ = function (fn, ms) { return addTimer(fn, ms, Array.prototype.slice.call(arguments, 2), true); };
var setImmediate_ = function (fn) { return addTimer(fn, 0, Array.prototype.slice.call(arguments, 1), false); };

// ---------- pm.sendRequest: queued here, sent by Rust through the app's engine ----------
var sends = [], waiting = {}, sendSeq = 0;
function sendRequest(req, cb) {
  if (typeof req === "string") req = { url: req };
  req = req || {};
  var headers = [];
  var h = req.header || req.headers || [];
  if (h && h._isList) h = h.all();
  if (Array.isArray(h)) h.forEach(function (x) { if (typeof x === "string") { var i = x.indexOf(":"); headers.push([x.slice(0, i).trim(), x.slice(i + 1).trim()]); } else if (x && x.key && !x.disabled) headers.push([String(x.key), str(x.value)]); });
  else Object.keys(h).forEach(function (k) { headers.push([k, str(h[k])]); });
  var b = req.body, body = { mode: "none" };
  if (typeof b === "string") body = { mode: "raw", raw: b };
  else if (b && b.mode === "raw") body = { mode: "raw", raw: typeof b.raw === "string" ? b.raw : JSON.stringify(b.raw) };
  else if (b && (b.mode === "urlencoded" || b.mode === "formdata")) {
    var src = b[b.mode] || [];
    if (src && src._isList) src = src.all();
    if (!Array.isArray(src)) src = Object.keys(src).map(function (k) { return { key: k, value: src[k] }; });
    body = { mode: b.mode }; body[b.mode] = src.filter(function (x) { return x && !x.disabled; }).map(function (x) { return { key: String(x.key), value: str(x.value) }; });
  }
  var id = ++sendSeq;
  sends.push({ id: id, method: String(req.method || "GET").toUpperCase(), url: replaceIn(String(req.url && req.url._isUrl ? req.url.toString() : req.url || "")), headers: headers, body: body });
  var p = new Promise(function (ok, fail) { waiting[id] = { ok: ok, fail: fail }; });
  var q = p.then(function (r) {
    if (cb) try { cb(null, r); } catch (e) { con.error(e); out.errors.push("pm.sendRequest callback: " + msgOf(e)); }
    return r;
  }, function (err) {
    if (cb) { try { cb(err, null); } catch (e) { con.error(e); } return undefined; }
    throw err;
  });
  pending.push(q);
  return q;
}

// ---------- require: Postman's small built-ins, then the workspace's packages ----------
function hexOf(bin) { var s = ""; for (var i = 0; i < bin.length; i++) s += (bin.charCodeAt(i) & 255 | 256).toString(16).slice(1); return s; }
function binOf(hex) { var s = ""; for (var i = 0; i + 1 < hex.length; i += 2) s += String.fromCharCode(parseInt(hex.substr(i, 2), 16)); return s; }
var B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
function btoa_(s) {
  s = String(s); var o = "";
  for (var i = 0; i < s.length; i += 3) {
    var a = s.charCodeAt(i), b = s.charCodeAt(i + 1), c = s.charCodeAt(i + 2);
    if (a > 255 || b > 255 || c > 255) throw new Error("btoa: the string has characters outside Latin1");
    var n = (a << 16) | ((b || 0) << 8) | (c || 0);
    o += B64[n >> 18 & 63] + B64[n >> 12 & 63] + (i + 1 < s.length ? B64[n >> 6 & 63] : "=") + (i + 2 < s.length ? B64[n & 63] : "=");
  }
  return o;
}
function atob_(s) {
  s = String(s).replace(/[\s=]/g, "").replace(/-/g, "+").replace(/_/g, "/"); var o = "", buf = 0, bits = 0;
  for (var i = 0; i < s.length; i++) {
    var v2 = B64.indexOf(s[i]); if (v2 < 0) throw new Error("atob: not valid base64");
    buf = (buf << 6) | v2; bits += 6;
    if (bits >= 8) { bits -= 8; o += String.fromCharCode((buf >> bits) & 255); }
  }
  return o;
}
function utf8bin(s) { return unescape(encodeURIComponent(String(s))); }
// crypto-js subset: hashes and HMACs computed in Rust, WordArrays carried as hex
function WordArray(hex) {
  return { _wa: true, hex: hex, sigBytes: hex.length / 2, toString: function (enc) { return (enc || Hex).stringify(this); }, concat: function (w) { this.hex += w.hex; this.sigBytes = this.hex.length / 2; return this; } };
}
function toHex(m) { return m && m._wa ? m.hex : hexOf(utf8bin(m === undefined || m === null ? "" : m)); }
var Hex = { stringify: function (w) { return w.hex; }, parse: function (s) { return WordArray(String(s).toLowerCase()); } };
var CryptoJS = {
  enc: {
    Hex: Hex,
    Utf8: { stringify: function (w) { return decodeURIComponent(escape(binOf(w.hex))); }, parse: function (s) { return WordArray(hexOf(utf8bin(s))); } },
    Latin1: { stringify: function (w) { return binOf(w.hex); }, parse: function (s) { return WordArray(hexOf(String(s))); } },
    Base64: { stringify: function (w) { return btoa_(binOf(w.hex)); }, parse: function (s) { return WordArray(hexOf(atob_(s))); } },
  },
  lib: { WordArray: { create: function () { return WordArray(""); }, random: function (n) { var h = ""; for (var i = 0; i < n; i++) h += (Math.random() * 256 | 256).toString(16).slice(1); return WordArray(h); } } },
};
CryptoJS.enc.Base64url = { stringify: function (w) { return CryptoJS.enc.Base64.stringify(w).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, ""); }, parse: CryptoJS.enc.Base64.parse };
["MD5", "SHA1", "SHA256", "SHA512"].forEach(function (alg) {
  CryptoJS[alg] = function (m) { return WordArray(host.hash(alg, toHex(m))); };
  CryptoJS["Hmac" + alg] = function (m, key) { return WordArray(host.hash(alg, toHex(m), toHex(key))); };
});
var uuid = { v4: function () { return host.uuid(); } };
uuid.default = uuid.v4;
var packages = input.packages || {}, loaded = {};
function require_(name) {
  name = String(name);
  if (name === "uuid") return uuid;
  if (name === "crypto-js") return CryptoJS;
  if (name === "atob") return atob_;
  if (name === "btoa") return btoa_;
  if (name === "chai") return { expect: expect, assert: assert, AssertionError: AssertionError };
  var key = has(packages, name) ? name : name.replace(/^@[^/]+\//, "");
  if (!has(packages, key)) {
    var have = Object.keys(packages);
    throw new Error("No package named \"" + name + "\". " + (have.length ? "This workspace has: " + have.join(", ") + "." : "Built in: uuid, crypto-js, atob, btoa, chai."));
  }
  if (loaded[key]) return loaded[key].exports;
  var module = { exports: {} };
  loaded[key] = module;
  new Function("module", "exports", "pm", "console", "require", String(packages[key]))(module, module.exports, pm, con, require_);
  return module.exports;
}

// pm.cookies.jar(): the cookie jar, for the domains allowed in the Cookies dialog. Callbacks
// run at once (cb(error, result)); changes go back to the app in out.jar.
function CookieJar() {
  var j = input.jar || { allowed: [], cookies: [] }, list = (j.cookies || []).slice();
  out.jar = out.jar || [];
  function hostOf(u) {
    var s = String(u === undefined ? "" : u), m = /^[a-z][a-z0-9+.-]*:\/\/(?:[^@\/?#]*@)?(\[[^\]]*\]|[^:\/?#]*)/i.exec(s);
    var h = m ? m[1] : s.split(/[\/:?#]/)[0];
    return h.replace(/^\[|\]$/g, "").toLowerCase();
  }
  function matches(h, d) { d = String(d).replace(/^\./, "").toLowerCase(); return !!d && (h === d || h.slice(-(d.length + 1)) === "." + d); }
  function check(url, cb) {
    var h = hostOf(url);
    if ((j.allowed || []).some(function (d) { return matches(h, d); })) return h;
    var e = new Error("Scripts may not use the cookies of \"" + h + "\". Allow the domain in the Cookies dialog.");
    if (typeof cb === "function") cb(e); else throw e;
    return null;
  }
  function of(h) { return list.filter(function (c) { return c.hostOnly ? h === c.domain : matches(h, c.domain); }); }
  function call(cb, v) { if (typeof cb === "function") cb(null, v); }
  return {
    get: function (url, name, cb) {
      var h = check(url, cb); if (h === null) return;
      var c = of(h).filter(function (c) { return c.name === String(name); }).pop();
      call(cb, c ? c.value : undefined);
    },
    getAll: function (url, opts, cb) {
      if (typeof opts === "function") cb = opts;
      var h = check(url, cb); if (h === null) return;
      call(cb, of(h).map(function (c) { return { name: c.name, value: c.value, domain: c.domain, path: c.path, secure: c.secure, httpOnly: c.httpOnly }; }));
    },
    set: function (url, name, value, cb) {
      if (name && typeof name === "object") { cb = value; value = name.value; name = name.name; }
      if (typeof value === "function") { cb = value; value = ""; }
      var h = check(url, cb); if (h === null) return;
      name = String(name); value = value === undefined || value === null ? "" : String(value);
      list = list.filter(function (c) { return !(c.name === name && c.domain === h); });
      list.push({ domain: h, path: "/", name: name, value: value, hostOnly: true });
      out.jar.push({ op: "set", host: h, name: name, value: value });
      call(cb, { name: name, value: value });
    },
    unset: function (url, name, cb) {
      var h = check(url, cb); if (h === null) return;
      name = String(name);
      list = list.filter(function (c) { return !(c.name === name && (c.hostOnly ? h === c.domain : matches(h, c.domain))); });
      out.jar.push({ op: "unset", host: h, name: name });
      call(cb);
    },
    clear: function (url, cb) {
      var h = check(url, cb); if (h === null) return;
      list = list.filter(function (c) { return !(c.hostOnly ? h === c.domain : matches(h, c.domain)); });
      out.jar.push({ op: "clear", host: h });
      call(cb);
    },
  };
}
var jarApi = null;

var info = input.info;
var pm = {
  environment: environment, collectionVariables: collectionVariables, globals: globals, variables: variables, iterationData: iterationData,
  request: request, response: res, test: test, expect: expect, sendRequest: sendRequest, vault: vault,
  require: require_,
  info: { eventName: input.phase === "test" ? "test" : "prerequest", requestName: request.name, requestId: request.id, iteration: info.iteration || 0, iterationCount: info.iterationCount || 1 },
  cookies: res ? res.cookies : Cookies(List([])),
  visualizer: {
    set: function (tpl, data, opts) {
      var d = data === undefined ? {} : data, html;
      try { html = hbs(String(tpl === undefined ? "" : tpl), d); } catch (e) { con.error("pm.visualizer.set: " + e.message); return; }
      var json = JSON.stringify(d).replace(/</g, "\\u003c");
      out.visual = { template: String(tpl === undefined ? "" : tpl), data: d, html: "<script>var pm={getData:function(cb){cb(null," + json + ")}};<\/script>" + html };
    },
    clear: function () { out.visual = null; },
  },
  execution: {
    skipRequest: function () { out.skip = true; },
    setNextRequest: function (n) { out.next = n === null || n === undefined ? null : String(n); },
    location: [],
  },
};
pm.execution.location.current = "";
pm.cookies.jar = function () { return jarApi || (jarApi = CookieJar()); };
pm.setNextRequest = pm.execution.setNextRequest;
// Legacy Postman API (older collections still use it)
var tests = {};
var postman = {
  setEnvironmentVariable: environment.set, getEnvironmentVariable: environment.get, clearEnvironmentVariable: environment.unset, clearEnvironmentVariables: environment.clear,
  setGlobalVariable: globals.set, getGlobalVariable: globals.get, clearGlobalVariable: globals.unset, clearGlobalVariables: globals.clear,
  getVariable: variables.get, setNextRequest: pm.execution.setNextRequest,
  getResponseHeader: function (k) { return res ? res.headers.get(k) : undefined; },
  getResponseCookie: function (k) { return res ? res.cookies.one(k) : undefined; },
};
// Globals Postman scripts may use (QuickJS has none of these)
G.atob = atob_; G.btoa = btoa_; G.CryptoJS = CryptoJS;
G.setTimeout = setTimeout_; G.setInterval = setInterval_; G.setImmediate = setImmediate_;
G.clearTimeout = G.clearInterval = G.clearImmediate = clearTimer;
G.console = con;

function settle(p) { return Promise.resolve(p).then(function () {}, function () {}); }
async function settleAll() {
  while (pending.length) { var now = pending; pending = []; await Promise.all(now.map(settle)); }
}
function lineOf(e) {
  var m = e && typeof e.stack === "string" && /anonymous[^\n]*?:(\d+)/.exec(e.stack);
  return m ? " (line " + Math.max(1, +m[1] - 2) + ")" : "";
}
var AsyncFunction = Object.getPrototypeOf(async function () {}).constructor;
var names = ["pm", "postman", "tests", "console", "require", "responseBody", "responseCode", "responseTime", "responseHeaders", "environment", "globals", "data", "iteration", "request"];

return {
  start: function () {
    (async function () {
      var body = res ? res.text() : undefined;
      for (var i = 0; i < input.chain.length; i++) {
        var sc = input.chain[i], label = sc.label ? sc.label + ": " : "";
        try {
          var f = new AsyncFunction(names.join(","), String(sc.code || ""));
          await f(pm, postman, tests, con, require_, body, res ? { code: res.code, name: res.status, detail: res.status } : undefined, res ? res.responseTime : undefined,
            res ? res.headers.toObject() : undefined, environment.toObject(), globals.toObject(), iterationData.toObject(), info.iteration || 0,
            { url: reqUrl.toString(), method: reqMethod, headers: reqHeaders.toObject(), data: reqBody.mode === "raw" ? reqBody.raw : reqBody.mode === "urlencoded" ? reqBody.urlencoded.toObject() : {}, name: request.name, id: request.id });
        } catch (e) {
          out.errors.push(label + (e && e.name ? e.name + ": " : "") + (e && e.message !== undefined ? e.message : String(e)) + lineOf(e));
        }
        await settleAll();
      }
      done = true;
    })();
  },
  done: function () { return done; },
  takeSends: function () { var s = sends; sends = []; return s.length ? JSON.stringify(s) : ""; },
  deliver: function (id, json) {
    var w = waiting[id]; delete waiting[id];
    if (!w) return;
    var x = JSON.parse(json);
    if (x.error !== undefined) { con.error("pm.sendRequest: " + x.error); w.fail(new Error(x.error)); } else w.ok(Response(x));
  },
  nextTimer: function () {
    if (!timers.length) return -1;
    var due = Math.min.apply(null, timers.map(function (t) { return t.due; }));
    return Math.max(0, due - Date.now());
  },
  fireTimer: function () {
    var now = Date.now();
    timers.slice().sort(function (a, b) { return a.due - b.due || a.id - b.id; }).forEach(function (t) {
      if (t.due > now || timers.indexOf(t) < 0) return;
      if (t.every) t.due = now + t.every; else timers = timers.filter(function (x) { return x !== t; });
      try { t.fn.apply(null, t.args); } catch (e) { out.errors.push("timer: " + msgOf(e)); }
      if (!t.every) t.done();
    });
  },
  finish: function () {
    Object.keys(tests).forEach(function (k) { out.tests.push({ name: k, passed: !!tests[k], error: tests[k] ? null : "tests[\"" + k + "\"] is false", skipped: false }); });
    if (JSON.stringify(reqBody) !== bodyBefore) reqChanged = true;
    if (reqChanged) out.request = {
      url: reqUrl.toString(), method: reqMethod,
      headers: reqHeaders.all().filter(function (h) { return !h.disabled; }).map(function (h) { return [h.key, str(h.value)]; }),
      body: reqBody.toJSON(),
    };
    return JSON.stringify(out);
  },
};
})
