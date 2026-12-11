// Tests for the script sandbox (crates/web/assets/sandbox.js), the Postman `pm` API.
//   node scripts/test-sandbox.js
// Runs the worker code in Node with a stand-in `self`. Standard library only.
"use strict";
const fs = require("fs");
const path = require("path");
const vm = require("vm");

const src = fs.readFileSync(path.join(__dirname, "../crates/web/assets/sandbox.js"), "utf8");

function run(input) {
  return new Promise((resolve) => {
    const self = { postMessage: (s) => resolve(JSON.parse(s)) };
    const ctx = vm.createContext({ self, JSON, Promise, Date, Math, URL, URLSearchParams, fetch, Object, Array, String, Error, RegExp, setTimeout });
    vm.runInContext(src, ctx);
    self.onmessage({ data: JSON.stringify(input) });
  });
}

let ok = 0, fail = 0;
function check(name, cond, extra) {
  if (cond) { ok++; console.log("  ok   " + name); } else { fail++; console.log("  FAIL " + name + "   " + JSON.stringify(extra || "").slice(0, 400)); }
}

const response = {
  code: 200, status: "OK", time: 42, size: 61,
  headers: [["Content-Type", "application/json"], ["X-Trace", "abc"]],
  body: JSON.stringify({ token: "t-123", user: { id: 7, roles: ["admin", "dev"] }, items: [{ id: 1 }, { id: 2 }] }),
};

(async () => {
  console.log("pre-request");
  let r = await run({
    phase: "prerequest",
    code: `
      pm.environment.set("ts", 12345);
      pm.collectionVariables.set("obj", {a: 1});
      pm.globals.unset("old");
      pm.variables.set("local", "only-here");
      pm.request.headers.add({ key: "X-Signed", value: pm.variables.replaceIn("{{base}}/sig") });
      pm.request.headers.upsert({ key: "Accept", value: "text/plain" });
      console.log("base is", pm.environment.get("base"), {n: 1});
    `,
    vars: { environment: { base: "https://api.test" }, collection: {}, globals: { old: "x" } },
    request: { method: "GET", url: "{{base}}/users", headers: [{ key: "Accept", value: "application/json", enabled: true }] },
    info: { requestName: "List users" },
  });
  check("no error", r.error === null, r.error);
  check("environment.set (numbers become text)", r.vars.environment.ts === "12345", r.vars);
  check("collectionVariables.set (objects become JSON)", r.vars.collection.obj === '{"a":1}', r.vars);
  check("globals.unset is reported as null", r.vars.globals.old === null, r.vars);
  check("local variables are not stored", !("local" in r.vars.environment), r.vars);
  check("headers.add with replaceIn", r.request && r.request.headers.some((h) => h.key === "X-Signed" && h.value === "https://api.test/sig"), r.request);
  check("headers.upsert replaces", r.request && r.request.headers.filter((h) => h.key === "Accept").length === 1 && r.request.headers.find((h) => h.key === "Accept").value === "text/plain", r.request);
  check("console.log is captured", r.logs[0] && r.logs[0].text.startsWith("base is https://api.test {"), r.logs);

  console.log("tests");
  r = await run({
    phase: "test",
    code: `
      pm.test("Status code is 200", function () { pm.response.to.have.status(200); });
      pm.test("Is OK", () => pm.response.to.be.ok);
      pm.test("Has token", () => { const j = pm.response.json(); pm.expect(j.token).to.be.a("string").and.not.empty; pm.environment.set("token", j.token); });
      pm.test("Deep checks", () => {
        const j = pm.response.json();
        pm.expect(j).to.have.property("user");
        pm.expect(j.user.roles).to.include("admin");
        pm.expect(j.items).to.have.lengthOf(2);
        pm.expect(j.user).to.eql({ id: 7, roles: ["admin", "dev"] });
        pm.expect(j).to.have.nested ? 0 : 0;
        pm.expect(pm.response.responseTime).to.be.below(1000);
        pm.expect(pm.response.headers.get("x-trace")).to.equal("abc");
        pm.response.to.have.header("Content-Type");
        pm.response.to.have.jsonBody("user.roles[1]", "dev");
        pm.expect(j.user.id).to.be.oneOf([1, 7]);
        pm.expect("abc").to.match(/b/);
      });
      pm.test("Fails with chai's message", () => pm.expect(pm.response.code).to.equal(201));
      pm.test("Negation", () => pm.expect(5).to.not.be.above(3));
      pm.test("Throws a real error", () => { undefinedThing.x; });
      tests["legacy check"] = responseCode.code === 200;
      postman.setEnvironmentVariable("legacy", "yes");
    `,
    vars: { environment: {}, collection: {}, globals: {} },
    request: { method: "GET", url: "https://api.test/users", headers: [] },
    response,
  });
  const t = Object.fromEntries(r.tests.map((x) => [x.name, x]));
  check("no script error", r.error === null, r.error);
  check("status test passes", t["Status code is 200"] && t["Status code is 200"].passed, t);
  check("to.be.ok passes", t["Is OK"].passed, t["Is OK"]);
  check("chained a(string).and.not.empty passes, token stored", t["Has token"].passed && r.vars.environment.token === "t-123", [t["Has token"], r.vars]);
  check("deep checks pass", t["Deep checks"].passed, t["Deep checks"]);
  check("a failure has chai's wording", !t["Fails with chai's message"].passed && t["Fails with chai's message"].error === "expected 200 to equal 201", t["Fails with chai's message"]);
  check("negation fails correctly", !t["Negation"].passed && /at most 3/.test(t["Negation"].error), t["Negation"]);
  check("a ReferenceError fails only its test", !t["Throws a real error"].passed && /ReferenceError/.test(t["Throws a real error"].error), t["Throws a real error"]);
  check("legacy tests[] and postman.set* work", t["legacy check"] && t["legacy check"].passed && r.vars.environment.legacy === "yes", r);
  check("no request change in tests", r.request === null, r.request);

  console.log("errors and limits");
  r = await run({ phase: "test", code: "pm.test('x', () => {}); throw new TypeError('boom')", vars: {}, request: {}, response });
  check("a top-level error is reported, earlier tests kept", r.error === "TypeError: boom" && r.tests.length === 1, r);
  r = await run({ phase: "prerequest", code: "require('lodash')", vars: {}, request: {} });
  check("require explains itself", /isn't available/.test(r.error || ""), r.error);
  r = await run({ phase: "prerequest", code: "self.postMessage('x'); importScripts('http://evil')", vars: {}, request: {} });
  check("self and importScripts are hidden from scripts", /TypeError|undefined/.test(r.error || ""), r.error);
  r = await run({ phase: "prerequest", code: "pm.variables.set('a','1'); pm.environment.set('b', pm.variables.replaceIn('{{a}}-{{$timestamp}}'))", vars: {}, request: {} });
  check("replaceIn with locals and dynamic variables", /^1-\d{10}$/.test(r.vars.environment.b || ""), r.vars);
  r = await run({ phase: "test", code: "pm.test('async', async () => { await null; pm.expect(1).to.equal(2); })", vars: {}, request: {}, response });
  check("async tests are awaited", r.tests[0] && r.tests[0].passed === false, r.tests);

  console.log("collection, folder and request scripts");
  r = await run({ phase: "test", vars: { local: { a: "1" }, data: { row: "r1" } }, request: {}, response, info: { iteration: 2, iterationCount: 5 },
    chain: [
      { label: "Collection", code: "pm.variables.set('fromCol', 'c'); pm.test('col test', () => {});" },
      { label: "Folder", code: "throw new Error('boom')" },
      { label: "", code: "pm.test('sees col var', () => pm.expect(pm.variables.get('fromCol')).to.equal('c')); pm.test('data', () => pm.expect(pm.iterationData.get('row')).to.equal('r1')); pm.test('iteration', () => pm.expect(pm.info.iteration).to.equal(2)); pm.execution.setNextRequest(null);" },
    ] });
  check("every script runs and shares variables", r.tests.length === 4 && r.tests.every((t) => t.passed), r.tests);
  check("an error names its script and doesn't stop the rest", /Folder: Error: boom/.test(r.error || ""), r.error);
  check("local variables come back", r.vars.local.fromCol === "c", r.vars);
  check("setNextRequest(null) reports null", "next" in r && r.next === null, r.next);

  console.log("visualizer");
  r = await run({ phase: "test", response, code: `
    var t = '<h1>{{title}}</h1>{{! a comment }}<table>{{#each response.items}}<tr class="{{#if @first}}first{{else}}rest{{/if}}"><td>{{@index}}</td><td>{{id}}</td><td>{{../title}}</td></tr>{{else}}<tr>none</tr>{{/each}}</table>'
      + '{{#with response.user}}<p>{{id}}: {{#each roles}}{{this}}{{#unless @last}}, {{/unless}}{{/each}}</p>{{/with}}<i>{{note}}</i><b>{{{note}}}</b>';
    pm.visualizer.set(t, { title: "Items", response: pm.response.json(), note: "<x>" });` });
  const vis = r.visual || "";
  check("pm.visualizer.set renders the template", vis.includes("<h1>Items</h1>") && vis.includes('<tr class="first"><td>0</td><td>1</td><td>Items</td></tr><tr class="rest"><td>1</td><td>2</td>'), vis);
  check("...with #with, #unless, @last and comments", vis.includes("<p>7: admin, dev</p>") && !vis.includes("comment"), vis);
  check("...escapes {{x}} but not {{{x}}}", vis.includes("<i>&#60;x&#62;</i>") && vis.includes("<b><x></b>"), vis);
  check("...and pm.getData() hands scripts the data, safely", vis.startsWith("<script>var pm={getData:") && vis.includes('"note":"\\u003cx>"'), vis.slice(0, 200));
  r = await run({ phase: "test", response, code: `pm.visualizer.set("{{#each x}}open", {x: [1]})` });
  check("an unclosed block is reported, not thrown", !r.visual && r.logs.some((l) => /not closed/.test(JSON.stringify(l))), r.logs);

  console.log(`\n${ok} passed, ${fail} failed`);
  process.exit(fail ? 1 : 0);
})();
