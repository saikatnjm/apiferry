# Scripts (`pm.*`)

Apiferry runs Postman-style scripts. Scripts written for Postman run as they are, in the desktop app, the
web app and on the [command line](cli.md).

## Where scripts go

Open a request's **Scripts** tab. There are two boxes:

- **Pre-request** runs before the request is sent. Use it to set a variable, sign a request or add a header.
- **Post-response** runs after the response arrives. Use it for tests and to save values from the response.

Collections and folders have the same two boxes. Before a request, Apiferry runs the collection's script,
then each folder's (outermost first), then the request's. They share variables. An error in one shows in
the Console and the next one still runs. A request is still sent when its pre-request script fails, as in
Postman.

Every script can use `await`. Promises, timers and `pm.sendRequest` calls finish before the next script
starts.

## Where scripts run

| App | Engine | Time limit |
|---|---|---|
| Desktop app | QuickJS, built into the app (32 MB of memory per run) | 5 seconds, not counting time spent waiting for `pm.sendRequest` |
| Web app | A separate worker in your browser | 10 seconds |
| `apiferry-server run` | [Node.js](https://nodejs.org), when it is installed. Without it, scripts are skipped with a note | |

Nothing a script does can reach your files or the rest of the app. Each run starts fresh.

## Variables

| Object | Scope |
|---|---|
| `pm.environment` | The active environment |
| `pm.collectionVariables` | The collection's variables |
| `pm.globals` | The workspace's globals |
| `pm.variables` | Variables for this run only. `get` looks everywhere |
| `pm.iterationData` | The current row of the Runner's data file (read-only) |
| `pm.vault` | Your own secrets, kept on your device only ([vault](cli.md#vault-your-own-secrets-pmvault)) |

Each one has `get`, `set`, `has`, `unset`, `clear`, `toObject` and `replaceIn`. `pm.vault` has `get`, `set` and
`unset`, which return promises (`await pm.vault.get("key")`).

`pm.variables.get("name")` looks in this order: run variables, data file, environment, collection, globals.
`{{name}}` in a request uses the same order.

Values a script sets are **current values**, as in Postman: they stay on your device and are not shared with
your team. The environment tab lists them below the shared values, with **Reset** to clear them. In the web
app, **Persist All** copies them into the shared values.

## The request: `pm.request`

| Use | What it gives |
|---|---|
| `pm.request.url` | The URL. `toString()`, `getHost()`, `getPath()`, `getQueryString()`, `getPathWithQuery()`, `getRemote()`, `update("...")`, `addQueryParams(...)`, `removeQueryParams(...)`, and `query` (a list) |
| `pm.request.method` | `"GET"`, `"POST"` and so on. Can be changed |
| `pm.request.headers` | A list (see below) |
| `pm.request.body` | `mode`, `raw`, `urlencoded`, `formdata`, `update(...)`, `isEmpty()`, `toString()` |
| `pm.request.addHeader`, `upsertHeader`, `removeHeader`, `getHeaders()` | Shortcuts for headers |
| `pm.request.name`, `pm.request.id` | The saved request's name and id |

In a pre-request script, changes to the URL, method, headers and body are sent.

Lists (headers, query parameters, form fields) have `get`, `has`, `one`, `add`, `append`, `upsert`, `remove`,
`clear`, `populate`, `repopulate`, `toObject`, `each`, `map`, `filter`, `find`, `all`, `count`, `idx` and
`toString`.

## The response: `pm.response`

| Use | What it gives |
|---|---|
| `pm.response.code` | The status code, for example `200` |
| `pm.response.status`, `reason()` | The status text, for example `"OK"` |
| `pm.response.responseTime` | Milliseconds |
| `pm.response.responseSize`, `size()` | Bytes |
| `pm.response.headers` | A list of headers |
| `pm.response.cookies` | Cookies the response set: `get`, `has`, `one`, `toObject`, `all`, `count`, `each` |
| `pm.response.text()`, `pm.response.json()` | The body |

## Tests

```js
pm.test("Status is 200", () => {
  pm.response.to.have.status(200);
});

pm.test("Returns the new user", () => {
  const user = pm.response.json();
  pm.expect(user).to.have.property("id");
  pm.expect(user.email).to.include("@");
});
```

- `pm.test(name, fn)`. `fn` can be `async`, or take a `done` callback.
- `pm.test.skip(name, fn)` shows the test as skipped.
- Results show in the response's **Test Results** tab, and in the Runner.

**`pm.expect`** supports the common chai words: `to`, `be`, `been`, `is`, `that`, `which`, `and`, `has`, `have`,
`with`, `at`, `of`, `same`, `does`, `still`, `also`, `but`, `own`, `not`, `deep`, `nested`, `any`, `all`.

Checks: `equal` (`eq`, `equals`), `eql`, `above` (`gt`), `below` (`lt`), `least` (`gte`), `most` (`lte`), `within`,
`closeTo`, `include` (`contain`, `includes`, `contains`), `string`, `property`, `ownProperty`, `lengthOf`,
`match`, `oneOf`, `a` / `an`, `keys`, `members`, `instanceOf`, `satisfy`, `throw`, and `true`, `false`, `null`,
`undefined`, `NaN`, `exist`, `finite`, `empty`.

**Response checks** (`pm.response.to.have...` or `pm.expect(pm.response)...`): `status(200)` or
`status("OK")`, `statusCode`, `statusReason`, `statusCodeClass(2)`, `header(name, value)`, `body(...)`,
`jsonBody(path, value)`, `jsonSchema(schema)`, `json`, `withBody`, and `ok`, `success`, `accepted`, `info`,
`redirection`, `clientError`, `serverError`, `error`, `badRequest`, `unauthorized`, `forbidden`, `notFound`,
`rateLimited`.

`jsonSchema` understands the common JSON Schema keywords (`type`, `properties`, `required`, `items`, `enum`
and similar), not every one.

`assert`, `assert.equal`, `assert.strictEqual`, `assert.deepEqual` and `assert.ok` also work, and
`require("chai")` gives `expect` and `assert`.

## Sending another request: `pm.sendRequest`

```js
const res = await pm.sendRequest({
  url: pm.variables.replaceIn("{{baseUrl}}/auth/token"),
  method: "POST",
  header: { "Content-Type": "application/json" },
  body: { mode: "raw", raw: JSON.stringify({ user: "demo" }) },
});
pm.environment.set("token", res.json().token);
```

A plain URL string works too. The old callback form, `pm.sendRequest(req, (err, res) => { ... })`, also works.
The request goes out through the same engine as **Send**, with your proxy and certificate settings.

## More

| Use | What it does |
|---|---|
| `pm.cookies.jar()` | Read and change the cookie jar: `get`, `getAll`, `set`, `unset`, `clear`. Only for domains you allow in the **Cookies** dialog |
| `pm.visualizer.set(template, data)` | Show the response as a page, using a Handlebars template. It appears under **Visualize** |
| `pm.execution.skipRequest()` | In a pre-request script: don't send this request |
| `pm.execution.setNextRequest(name)` | In the Runner: run this request next (`null` stops the run). Also `postman.setNextRequest` |
| `pm.info` | `eventName`, `requestName`, `requestId`, `iteration`, `iterationCount` |
| `pm.require(name)` | Shared code: your workspace's [packages](cli.md#packages-shared-script-code-pmrequire), or the built-ins below |
| `console.log`, `info`, `warn`, `error`, `time`, `timeEnd` | Write to the Console (**Ctrl+Alt+C**) |
| `setTimeout`, `setInterval`, `setImmediate` and their `clear...` | Timers |
| `atob`, `btoa` | Base64 |
| `CryptoJS` | `MD5`, `SHA1`, `SHA256`, `SHA512`, their `Hmac...` forms, and `enc.Hex`, `enc.Utf8`, `enc.Latin1`, `enc.Base64`, `enc.Base64url` |

Built-in packages for `require(...)` and `pm.require(...)`: `uuid` (`uuid.v4()`), `crypto-js`, `atob`, `btoa`, `chai`.

Older Postman scripts work too: `postman.setEnvironmentVariable` and the other `postman.*` calls,
`tests["name"] = true`, `responseBody`, `responseCode`, `responseTime`, `responseHeaders`, `environment`,
`globals`, `data`, `iteration` and `request`.

## Not available yet

- lodash (`_`), `moment`, `cheerio`, `xml2Json`, `tv4` and `ajv`.
- Encryption in `CryptoJS` (AES and others). Hashes and HMACs work.
- Node.js modules such as `fs` or `path`. Scripts can't read your files.

A script that uses them stops with an error that says what is missing. You can often replace them with a
few lines in a [package](cli.md#packages-shared-script-code-pmrequire).
