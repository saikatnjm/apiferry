# Running collections outside the app

## The command line: `apiferry-server run`

The same binary that serves Apiferry also runs a collection from a file, the job Newman does
for Postman. Use it in CI, a cron job, or a terminal:

```bash
apiferry-server run my-api.postman_collection.json -e staging.postman_environment.json
```

It reads Postman collections (v2.0 and v2.1), Apiferry exports, and anything else the app
imports (Insomnia, OpenAPI and so on). Environments are Postman or Apiferry environment exports.

| Option | What it does |
|---|---|
| `-e, --environment <file>` | an environment export |
| `-g, --globals <file>` | globals (an environment export) |
| `-d, --iteration-data <file>` | CSV or JSON rows, one iteration each (`pm.iterationData`) |
| `-n, --iteration-count <n>` | run the collection n times |
| `--folder <name>` | only this folder |
| `--env-var key=value` | set an environment variable (repeatable) |
| `--global-var key=value` | set a global variable (repeatable) |
| `--delay-request <ms>` | wait between requests |
| `--timeout-request <ms>` | per request (default 30000) |
| `-k, --insecure` | don't check TLS certificates |
| `--bail` | stop at the first failure |
| `--reporter-json <file>` | write every result as JSON |
| `--packages <folder>` | `pm.require` packages: one `name.js` file per package |
| `-s, --silent` | print only the summary |

The exit code is 0 when every test passed and every request was sent, 1 when not, and 2 when
the command itself is wrong (for example a missing file). That makes it a CI step:

```yaml
- run: apiferry-server run api-tests.json -e ci.json --reporter-json results.json
```

**Scripts.** Pre-request and test scripts run in [Node.js](https://nodejs.org) with the app's own
`pm` sandbox, so they behave as they do in the app. Without Node.js, requests still run and
scripts are skipped with a note. Requests are sent by the same Rust engine as the app's.
WebSocket, Socket.IO, MQTT and gRPC requests are not run, as in the app's Runner.

## Monitors: scheduled runs on the server

In the app, open a collection's menu and choose **Monitor**. Pick how often (every 5 minutes up
to daily) and an environment, then **Start monitoring**. The server runs the collection on that
schedule and keeps the last result: the requests, their status and time, and the tests that
failed. **Run now** runs it at once. Scripts run when the server machine has Node.js.

A monitor uses the collection and environment as they are saved on the server. Globals and
vault secrets are kept in each person's browser, so a monitor doesn't see them; put what a
monitor needs in the environment.

## Packages: shared script code (`pm.require`)

**Workspace menu → Packages** holds code that every script in the workspace can load. A package
sets `module.exports`:

```js
// package "auth"
module.exports = {
  bearer: (token) => ({ key: "Authorization", value: "Bearer " + token }),
};
```

```js
// any pre-request script
const auth = pm.require("auth");
pm.request.headers.upsert(auth.bearer(pm.environment.get("token")));
```

`pm.require("@team/auth")` finds `auth` too, so scripts written for Postman's Package Library work.
For the command line, put each package in a folder as `auth.js` and pass `--packages <folder>`.

## Vault: your own secrets (`pm.vault`)

**Vault** in the status bar keeps secrets in your browser only. They are never sent to the
server, shared with your team, or exported. Use them as `{{vault:name}}` in requests, or in scripts:

```js
const key = await pm.vault.get("stripe-key");
await pm.vault.set("session", pm.response.json().session);
```
