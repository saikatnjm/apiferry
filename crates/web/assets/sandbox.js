// Apiferry script sandbox: runs Postman pre-request and test scripts (the `pm` API) in a Web
// Worker, i.e. in the browser's own JavaScript engine. A worker has no page, no DOM and no
// localStorage (so no session token); it is created for one run and thrown away after it.
// This file is inlined into index.html as text and started from a Blob URL.
"use strict";
self.onmessage = function (e) {
  var input = JSON.parse(e.data);
  run(input).then(function (out) { self.postMessage(JSON.stringify(out)); });
};

// ---------- Handlebars subset for pm.visualizer: {{x.y}}, {{{raw}}}, {{#each}}, {{#if}},
// {{#unless}}, {{#with}}, {{else}}, {{this}}, {{@index}}, {{@key}}, {{@first}}, {{@last}}, ../ ----------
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
    } else if (body === "else" && stack.length > 1) {
      top.inElse = true;
    } else {
      cur.push({ t: m[1] ? "raw" : "var", v: body });
    }
  }
  if (stack.length > 1) throw new Error("{{#" + stack[stack.length - 1].t + "}} is not closed");
  if (pos < tpl.length) (stack[0].kids).push({ t: "text", v: tpl.slice(pos) });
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

function run(input) {
  var out = { tests: [], logs: [], vars: { environment: {}, collection: {}, globals: {}, local: {}, vault: {} }, request: null, error: null };
  var pending = [];

  // ---------- variables ----------
  function Scope(name, values, track) {
    var m = Object.assign({}, values || {});
    var changes = track ? out.vars[name] : null;
    var api = {
      get: function (k) { return Object.prototype.hasOwnProperty.call(m, k) ? m[k] : undefined; },
      has: function (k) { return Object.prototype.hasOwnProperty.call(m, k); },
      set: function (k, v) {
        k = String(k);
        v = v === undefined || v === null ? "" : typeof v === "object" ? JSON.stringify(v) : String(v);
        m[k] = v; if (changes) changes[k] = v;
      },
      unset: function (k) { delete m[k]; if (changes) changes[k] = null; },
      clear: function () { Object.keys(m).forEach(api.unset); },
      toObject: function () { return Object.assign({}, m); },
      replaceIn: function (t) { return replaceIn(t); },
      name: name,
    };
    return api;
  }
  var v = input.vars || {};
  var environment = Scope("environment", v.environment, true);
  var collectionVariables = Scope("collection", v.collection, true);
  var globals = Scope("globals", v.globals, true);
  var local = Scope("local", v.local, true);
  var iterationData = Scope("data", v.data, false);
  // pm.vault: secrets kept only on this computer (never synced); async, as in Postman
  var vaultScope = Scope("vault", v.vault, true);
  var vault = {
    get: function (k) { return Promise.resolve(vaultScope.get(String(k))); },
    set: function (k, val) { vaultScope.set(k, val); return Promise.resolve(); },
    unset: function (k) { vaultScope.unset(String(k)); return Promise.resolve(); },
  };
  function lookup(k) {
    if (k.indexOf("vault:") === 0) return vaultScope.get(k.slice(6));
    var scopes = [local, iterationData, environment, collectionVariables, globals];
    for (var i = 0; i < scopes.length; i++) if (scopes[i].has(k)) return scopes[i].get(k);
    return dynamic(k);
  }
  function dynamic(k) {
    var hex = function (n) { var s = ""; while (n--) s += Math.floor(Math.random() * 16).toString(16); return s; };
    switch (k) {
      case "$guid": case "$randomUUID": return hex(8) + "-" + hex(4) + "-4" + hex(3) + "-" + "89ab"[Math.floor(Math.random() * 4)] + hex(3) + "-" + hex(12);
      case "$timestamp": return String(Math.floor(Date.now() / 1000));
      case "$isoTimestamp": return new Date().toISOString();
      case "$randomInt": return String(Math.floor(Math.random() * 1001));
      case "$randomBoolean": return String(Math.random() < 0.5);
      default: return undefined;
    }
  }
  function replaceIn(t) {
    if (typeof t !== "string") return t;
    for (var depth = 0; depth < 5 && /\{\{[^{}]+\}\}/.test(t); depth++) {
      t = t.replace(/\{\{([^{}]+)\}\}/g, function (all, k) { var x = lookup(k.trim()); return x === undefined ? all : x; });
    }
    return t;
  }
  var variables = Object.assign(Scope("local", {}, false), {
    get: lookup,
    has: function (k) { return lookup(k) !== undefined; },
    set: local.set, unset: local.unset,
    toObject: function () { return Object.assign({}, globals.toObject(), collectionVariables.toObject(), environment.toObject(), local.toObject()); },
    replaceIn: replaceIn,
  });

  // ---------- console ----------
  function fmt(a) {
    if (typeof a === "string") return a;
    if (a instanceof Error) return a.name + ": " + a.message;
    try { return JSON.stringify(a, null, 2); } catch (e) { return String(a); }
  }
  function logger(level) {
    return function () { if (out.logs.length < 500) out.logs.push({ level: level, text: Array.prototype.map.call(arguments, fmt).join(" ").slice(0, 20000) }); };
  }
  var con = { log: logger("log"), info: logger("info"), warn: logger("warn"), error: logger("error"), debug: logger("log") };

  // ---------- headers ----------
  function HeaderList(list) {
    var items = (list || []).map(function (h) { return { key: h.key, value: h.value, disabled: h.enabled === false }; });
    var find = function (k) { k = String(k).toLowerCase(); return items.filter(function (h) { return !h.disabled && h.key.toLowerCase() === k; })[0]; };
    var hl = {
      get: function (k) { var h = find(k); return h ? h.value : undefined; },
      has: function (k, val) { var h = find(k); return !!h && (val === undefined || h.value === val); },
      add: function (h) { if (typeof h === "string") { var i = h.indexOf(":"); h = { key: h.slice(0, i).trim(), value: h.slice(i + 1).trim() }; } items.push({ key: h.key, value: String(h.value), disabled: false }); changed(); },
      upsert: function (h) { var x = find(h.key); if (x) { x.value = String(h.value); changed(); } else hl.add(h); },
      remove: function (k) { k = String(k).toLowerCase(); items = items.filter(function (h) { return h.key.toLowerCase() !== k; }); changed(); },
      toObject: function () { var o = {}; items.forEach(function (h) { if (!h.disabled) o[h.key] = h.value; }); return o; },
      each: function (f) { items.filter(function (h) { return !h.disabled; }).forEach(f); },
      all: function () { return items.slice(); },
      count: function () { return items.filter(function (h) { return !h.disabled; }).length; },
      _items: function () { return items; },
    };
    return hl;
  }
  function changed() { reqChanged = true; }

  // ---------- request ----------
  var reqChanged = false;
  var r = input.request || {};
  var reqHeaders = HeaderList(r.headers);
  var reqUrl = r.url || "";
  var reqMethod = r.method || "GET";
  var request = {
    get method() { return reqMethod; }, set method(m) { reqMethod = String(m).toUpperCase(); changed(); },
    url: {
      toString: function () { return reqUrl; },
      update: function (u) { reqUrl = String(u); changed(); },
      getHost: function () { try { return new URL(replaceIn(reqUrl)).hostname; } catch (e) { return ""; } },
      getPath: function () { try { return new URL(replaceIn(reqUrl)).pathname; } catch (e) { return ""; } },
      query: { get: function (k) { try { return new URL(replaceIn(reqUrl)).searchParams.get(k); } catch (e) { return null; } } },
    },
    headers: reqHeaders,
    body: r.body || {},
    name: (input.info || {}).requestName || "",
  };

  // ---------- response ----------
  var res = null;
  if (input.response) {
    var rr = input.response;
    var resHeaders = HeaderList((rr.headers || []).map(function (h) { return { key: h[0], value: h[1] }; }));
    var parsed;
    res = {
      code: rr.code, status: rr.status, responseTime: rr.time, responseSize: rr.size, headers: resHeaders,
      text: function () { return rr.body; },
      json: function () { if (parsed === undefined) parsed = JSON.parse(rr.body); return parsed; },
    };
    var assertRes = function (cond, msg) { if (!cond) throw new AssertionError(msg); };
    var resTo = {
      have: {
        status: function (s) {
          if (typeof s === "number") assertRes(rr.code === s, "expected response to have status code " + s + " but got " + rr.code);
          else assertRes(rr.status === s, "expected response to have status reason '" + s + "' but got '" + rr.status + "'");
        },
        header: function (k, val) {
          assertRes(resHeaders.has(k), "expected response to have header '" + k + "'");
          if (val !== undefined) assertRes(resHeaders.get(k) === val, "expected response header '" + k + "' to be '" + val + "' but got '" + resHeaders.get(k) + "'");
        },
        body: function (b) {
          if (b === undefined) assertRes(rr.body.length > 0, "expected response to have a body");
          else if (b instanceof RegExp) assertRes(b.test(rr.body), "expected response body to match " + b);
          else assertRes(rr.body === b, "expected response body to equal '" + b + "'");
        },
        jsonBody: function (path, val) {
          var j; try { j = res.json(); } catch (e) { throw new AssertionError("expected response to have a JSON body"); }
          if (path === undefined) return;
          var got = getPath(j, path);
          assertRes(got !== undefined, "expected response JSON to have '" + path + "'");
          if (val !== undefined) assertRes(deepEq(got, val), "expected response JSON '" + path + "' to equal " + fmt(val) + " but got " + fmt(got));
        },
        responseTime: { below: function (ms) { assertRes(rr.time < ms, "expected response time " + rr.time + " ms to be below " + ms + " ms"); } },
      },
      be: {
        get ok() { assertRes(rr.code >= 200 && rr.code < 300, "expected response code to be 2XX but got " + rr.code); return true; },
        get success() { return resTo.be.ok; },
        get json() { try { res.json(); } catch (e) { throw new AssertionError("expected response body to be valid JSON"); } return true; },
        get error() { assertRes(rr.code >= 400, "expected response code to be 4XX or 5XX but got " + rr.code); return true; },
        get clientError() { assertRes(rr.code >= 400 && rr.code < 500, "expected response code to be 4XX but got " + rr.code); return true; },
        get serverError() { assertRes(rr.code >= 500, "expected response code to be 5XX but got " + rr.code); return true; },
        get notFound() { assertRes(rr.code === 404, "expected response code to be 404 but got " + rr.code); return true; },
        get unauthorized() { assertRes(rr.code === 401, "expected response code to be 401 but got " + rr.code); return true; },
        get forbidden() { assertRes(rr.code === 403, "expected response code to be 403 but got " + rr.code); return true; },
        get badRequest() { assertRes(rr.code === 400, "expected response code to be 400 but got " + rr.code); return true; },
      },
    };
    resTo.have.status.code = resTo.have.status;
    res.to = resTo;
  }
  function getPath(o, path) {
    return String(path).replace(/\[(\d+)\]/g, ".$1").split(".").filter(Boolean).reduce(function (x, k) { return x == null ? undefined : x[k]; }, o);
  }

  // ---------- assertions (a chai-style subset) ----------
  function AssertionError(msg) { this.name = "AssertionError"; this.message = msg; }
  AssertionError.prototype = Object.create(Error.prototype);
  function deepEq(a, b) {
    if (a === b) return true;
    if (typeof a !== "object" || typeof b !== "object" || a === null || b === null) return a !== a && b !== b;
    if (Array.isArray(a) !== Array.isArray(b)) return false;
    var ka = Object.keys(a), kb = Object.keys(b);
    if (ka.length !== kb.length) return false;
    return ka.every(function (k) { return deepEq(a[k], b[k]); });
  }
  function typeOf(x) { return x === null ? "null" : Array.isArray(x) ? "array" : typeof x; }
  function show(x) { return typeof x === "string" ? "'" + x + "'" : fmt(x); }
  function expect(actual, note) { return new Assertion(actual, note); }
  function Assertion(actual, note) { this._a = actual; this._not = false; this._deep = false; this._note = note; }
  var A = Assertion.prototype;
  ["to", "be", "been", "is", "that", "which", "and", "has", "have", "with", "at", "of", "same", "does", "still", "also", "any", "all"].forEach(function (w) {
    Object.defineProperty(A, w, { get: function () { return this; } });
  });
  Object.defineProperty(A, "not", { get: function () { this._not = !this._not; return this; } });
  Object.defineProperty(A, "deep", { get: function () { this._deep = true; return this; } });
  A._check = function (ok, msg, negMsg) {
    if (this._not ? ok : !ok) throw new AssertionError((this._note ? this._note + ": " : "") + (this._not ? negMsg : msg));
    return this;
  };
  A.equal = A.equals = A.eq = function (b) {
    var ok = this._deep ? deepEq(this._a, b) : this._a === b;
    return this._check(ok, "expected " + show(this._a) + " to " + (this._deep ? "deeply " : "") + "equal " + show(b), "expected " + show(this._a) + " to not equal " + show(b));
  };
  A.eql = A.eqls = function (b) { return this._check(deepEq(this._a, b), "expected " + show(this._a) + " to deeply equal " + show(b), "expected " + show(this._a) + " to not deeply equal " + show(b)); };
  A.above = A.gt = A.greaterThan = function (n) { return this._check(this._a > n, "expected " + show(this._a) + " to be above " + n, "expected " + show(this._a) + " to be at most " + n); };
  A.below = A.lt = A.lessThan = function (n) { return this._check(this._a < n, "expected " + show(this._a) + " to be below " + n, "expected " + show(this._a) + " to be at least " + n); };
  A.least = A.gte = function (n) { return this._check(this._a >= n, "expected " + show(this._a) + " to be at least " + n, "expected " + show(this._a) + " to be below " + n); };
  A.most = A.lte = function (n) { return this._check(this._a <= n, "expected " + show(this._a) + " to be at most " + n, "expected " + show(this._a) + " to be above " + n); };
  A.within = function (lo, hi) { return this._check(this._a >= lo && this._a <= hi, "expected " + show(this._a) + " to be within " + lo + ".." + hi, "expected " + show(this._a) + " to not be within " + lo + ".." + hi); };
  A.include = A.includes = A.contain = A.contains = function (x) {
    var a = this._a, ok;
    if (typeof a === "string") ok = a.indexOf(x) >= 0;
    else if (Array.isArray(a)) ok = a.some(function (y) { return deepEq(y, x); });
    else if (a && typeof a === "object" && x && typeof x === "object") ok = Object.keys(x).every(function (k) { return deepEq(a[k], x[k]); });
    else ok = false;
    return this._check(ok, "expected " + show(a) + " to include " + show(x), "expected " + show(a) + " to not include " + show(x));
  };
  A.property = function (name, val) {
    var a = this._a, has = a != null && (this._deep ? getPath(a, name) !== undefined : name in Object(a));
    var got = this._deep ? getPath(a, name) : a != null ? a[name] : undefined;
    if (arguments.length < 2) { this._check(has, "expected " + show(a) + " to have property '" + name + "'", "expected " + show(a) + " to not have property '" + name + "'"); return new Assertion(got); }
    return this._check(has && deepEq(got, val), "expected " + show(a) + " to have property '" + name + "' of " + show(val) + ", but got " + show(got), "expected " + show(a) + " to not have property '" + name + "' of " + show(val));
  };
  A.lengthOf = A.length = function (n) { var l = this._a == null ? undefined : this._a.length; return this._check(l === n, "expected " + show(this._a) + " to have a length of " + n + " but got " + l, "expected " + show(this._a) + " to not have a length of " + n); };
  A.match = A.matches = function (re) { return this._check(re.test(String(this._a)), "expected " + show(this._a) + " to match " + re, "expected " + show(this._a) + " not to match " + re); };
  A.oneOf = function (list) { var a = this._a; return this._check(list.some(function (x) { return deepEq(x, a); }), "expected " + show(a) + " to be one of " + show(list), "expected " + show(a) + " to not be one of " + show(list)); };
  A.a = A.an = function (t) { var got = typeOf(this._a); return this._check(got === String(t).toLowerCase(), "expected " + show(this._a) + " to be a" + (/^[aeiou]/.test(t) ? "n " : " ") + t, "expected " + show(this._a) + " not to be a " + t); };
  A.keys = function () {
    var want = Array.prototype.concat.apply([], arguments), a = this._a || {};
    return this._check(want.every(function (k) { return k in Object(a); }), "expected " + show(a) + " to have keys " + show(want), "expected " + show(a) + " to not have keys " + show(want));
  };
  A.members = function (list) { var a = this._a || []; return this._check(list.every(function (x) { return a.some(function (y) { return deepEq(x, y); }); }), "expected " + show(a) + " to have members " + show(list), "expected " + show(a) + " to not have members " + show(list)); };
  A.instanceOf = A.instanceof = function (C) { return this._check(this._a instanceof C, "expected " + show(this._a) + " to be an instance of " + (C && C.name), "expected " + show(this._a) + " not to be an instance of " + (C && C.name)); };
  A.satisfy = function (f) { return this._check(!!f(this._a), "expected " + show(this._a) + " to satisfy the condition", "expected " + show(this._a) + " to not satisfy the condition"); };
  A.throw = function () { var threw = false; try { this._a(); } catch (e) { threw = true; } return this._check(threw, "expected function to throw", "expected function not to throw"); };
  var flags = {
    ok: function (a) { return !!a; }, true: function (a) { return a === true; }, false: function (a) { return a === false; },
    null: function (a) { return a === null; }, undefined: function (a) { return a === undefined; }, NaN: function (a) { return a !== a; },
    exist: function (a) { return a != null; },
    empty: function (a) { return a == null ? false : typeof a === "string" || Array.isArray(a) ? a.length === 0 : typeof a === "object" ? Object.keys(a).length === 0 : false; },
  };
  Object.keys(flags).forEach(function (k) {
    Object.defineProperty(A, k, { get: function () { return this._check(flags[k](this._a), "expected " + show(this._a) + " to be " + k, "expected " + show(this._a) + " to not be " + k); } });
  });
  // Postman's own: expect(pm.response).to.have.status(200) etc. work when given the response
  var origStatus = A.status;
  A.status = function (s) { if (this._a && this._a.to && this._a.to.have) { this._a.to.have.status(s); return this; } return origStatus ? origStatus.call(this, s) : this; };
  A.header = function (k, v2) { if (this._a && this._a.to) { this._a.to.have.header(k, v2); return this; } return this.property(k); };

  // ---------- tests ----------
  function test(name, fn) {
    var t = { name: String(name), passed: true, error: null };
    out.tests.push(t);
    if (typeof fn !== "function") { t.skipped = true; return; }
    try {
      var p = fn(function () {});
      if (p && typeof p.then === "function") pending.push(p.then(null, function (e) { t.passed = false; t.error = msgOf(e); }));
    } catch (e) { t.passed = false; t.error = msgOf(e); }
  }
  test.skip = function (name) { out.tests.push({ name: String(name), passed: true, skipped: true, error: null }); };
  function msgOf(e) { return e && e.message ? (e.name && e.name !== "AssertionError" && e.name !== "Error" ? e.name + ": " : "") + e.message : String(e); }

  // ---------- pm.sendRequest (network rules of the page still apply, e.g. CORS) ----------
  function sendRequest(req, cb) {
    if (typeof req === "string") req = { url: req };
    var headers = {};
    var h = req.header || req.headers || [];
    if (Array.isArray(h)) h.forEach(function (x) { if (x && x.key) headers[x.key] = x.value; }); else Object.assign(headers, h);
    var body;
    if (req.body) body = req.body.mode === "urlencoded" ? new URLSearchParams((req.body.urlencoded || []).map(function (x) { return [x.key, x.value]; })).toString() : req.body.raw;
    var t0 = Date.now();
    var p = fetch(replaceIn(req.url), { method: req.method || "GET", headers: headers, body: body }).then(function (resp) {
      return resp.text().then(function (txt) {
        var hs = []; resp.headers.forEach(function (val, key) { hs.push({ key: key, value: val }); });
        var o = { code: resp.status, status: resp.statusText, headers: HeaderList(hs), responseTime: Date.now() - t0, text: function () { return txt; }, json: function () { return JSON.parse(txt); } };
        if (cb) try { cb(null, o); } catch (e) { con.error(e); }
        return o;
      });
    }, function (err) {
      con.error("pm.sendRequest: " + err.message + " (in the browser, the other server must allow it: CORS)");
      if (cb) try { cb(err, null); } catch (e) { con.error(e); }
    });
    pending.push(p);
    return p;
  }

  var pm = {
    environment: environment, collectionVariables: collectionVariables, globals: globals, variables: variables, iterationData: iterationData,
    request: request, response: res, test: test, expect: expect, sendRequest: sendRequest, vault: vault,
    require: function (n) { return req2(n); },
    info: { eventName: input.phase === "test" ? "test" : "prerequest", requestName: request.name, requestId: (input.info || {}).requestId || "", iteration: (input.info || {}).iteration || 0, iterationCount: (input.info || {}).iterationCount || 1 },
    cookies: { get: function (k) { var c = (res && res.headers.get("set-cookie")) || ""; var m = new RegExp("(?:^|[;,]\\s*)" + k + "=([^;]*)").exec(c); return m ? m[1] : undefined; }, has: function (k) { return pm.cookies.get(k) !== undefined; } },
    visualizer: { set: function (tpl, data) {
      var html;
      try { html = hbs(String(tpl === undefined ? "" : tpl), data === undefined ? {} : data); } catch (e) { con.error("pm.visualizer.set: " + e.message); return; }
      // pm.getData(cb) inside the template's own <script>, as in Postman
      var json = JSON.stringify(data === undefined ? {} : data).replace(/</g, "\\u003c");
      out.visual = "<script>var pm={getData:function(cb){cb(null," + json + ")}};<\/script>" + html;
    } },
    execution: { skipRequest: function () { out.skip = true; }, setNextRequest: function (n) { out.next = n === null || n === undefined ? null : String(n); } },
  };
  // Legacy Postman API (older collections still use it)
  var tests = {};
  var postman = {
    setEnvironmentVariable: environment.set, getEnvironmentVariable: environment.get, clearEnvironmentVariable: environment.unset,
    setGlobalVariable: globals.set, getGlobalVariable: globals.get, clearGlobalVariable: globals.unset,
    setNextRequest: pm.execution.setNextRequest,
    getResponseHeader: function (k) { return res ? res.headers.get(k) : undefined; },
  };
  // pm.require / require: the workspace's packages (Packages in the workspace menu), each a
  // script that fills module.exports, as in Postman's Package Library
  var packages = input.packages || {}, loaded = {};
  function req2(name) {
    name = String(name);
    var key = Object.prototype.hasOwnProperty.call(packages, name) ? name : name.replace(/^@[^/]+\//, "");
    if (!Object.prototype.hasOwnProperty.call(packages, key)) {
      var have = Object.keys(packages);
      throw new Error("No package named \"" + name + "\". " + (have.length ? "This workspace has: " + have.join(", ") + "." : "Add packages under Packages in the workspace menu."));
    }
    if (loaded[key]) return loaded[key].exports;
    var module = { exports: {} };
    loaded[key] = module;
    new Function("module", "exports", "pm", "console", "require", String(packages[key]))(module, module.exports, pm, con, req2);
    return module.exports;
  }

  var started = Date.now();
  // Collection, folder and request scripts run one after another, as in Postman, sharing
  // variables; an error in one doesn't stop the next.
  var chain = Array.isArray(input.chain) ? input.chain : [{ label: "", code: input.code }];
  var body = res ? res.text() : undefined;
  var errors = [];
  chain.forEach(function (sc) {
    try {
      var f = new Function("pm", "postman", "tests", "console", "require", "responseBody", "responseCode", "responseTime", "responseHeaders", "environment", "globals", "request", "importScripts", "self", "postMessage",
        String(sc.code || ""));
      f(pm, postman, tests, con, req2, body, res ? { code: res.code, name: res.status } : undefined, res ? res.responseTime : undefined,
        res ? res.headers.toObject() : undefined, environment.toObject(), globals.toObject(),
        { url: reqUrl, method: reqMethod, headers: reqHeaders.toObject() }, undefined, undefined, undefined);
    } catch (e) {
      errors.push((sc.label ? sc.label + ": " : "") + (e && e.name ? e.name + ": " : "") + (e && e.message ? e.message : String(e)));
    }
  });
  if (errors.length) out.error = errors.join("\n");
  return Promise.all(pending.map(function (p) { return Promise.resolve(p).then(null, function () {}); })).then(function () {
    Object.keys(tests).forEach(function (k) { out.tests.push({ name: k, passed: !!tests[k], error: tests[k] ? null : "tests[\"" + k + "\"] is false" }); });
    if (reqChanged) out.request = { url: reqUrl, method: reqMethod, headers: reqHeaders._items().map(function (h) { return { key: h.key, value: h.value, enabled: !h.disabled }; }) };
    out.ms = Date.now() - started;
    return out;
  });
}
