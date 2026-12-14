# Switching from Postman

Apiferry works the way Postman does: the same layout, the same names, the same shortcuts and the same
`pm.*` scripts. Moving takes three steps and a few minutes.

## 1. Export from Postman

Pick whichever is easiest:

- **One collection:** in Postman, open the collection's **...** menu → **Export** → **Collection v2.1** → **Export**.
- **One environment:** **Environments** → the environment's **...** menu → **Export**.
- **Everything at once:** **Settings** → **Data** → **Export data**. Postman sends you a link to a zip file.
  Unzip it: it has one JSON file for your collections and environments, plus one file per collection
  and environment.

Globals export like an environment, and come into Apiferry as an environment.

## 2. Import into Apiferry

1. Open Apiferry. Pick **This computer**, or sign in to your team server.
2. Click the **Import** button above the collections, or press **Ctrl+O**.
3. Drop a file in, choose one, or paste its text. Apiferry shows what it found (collections, requests,
   environments) before it adds anything.
4. Click **Import**. Repeat for each file.

Then pick your environment at the top right and press **Ctrl+Enter** to send.

Importing into a team server? Everyone in that workspace sees the collections at once.

### Updating a collection from its OpenAPI / Swagger spec

When the API gains endpoints, import the spec again (a link, a file or pasted text). If the
workspace already has a collection with these endpoints, Import shows **Add to** that collection
and where each new request goes:

- **Already there** (same method and path, whatever the variable names): left as they are, so
  examples, scripts and edits your team made are never overwritten.
- **New**: into the folder of the same name, else the folder where its neighbouring paths live
  (`/transaction/refund/` goes where `/transaction/create/` is), else a new folder named after
  the spec's tag.

Change the collection, any group's folder, or untick requests, then **Add N new requests**.
Nothing is deleted: an endpoint the spec renamed shows up as new, and the old request stays.
Pick **A new collection** to import the whole spec separately instead.

## 3. Keep working

Everything is where you expect it: the sidebar with Collections, Environments and History, request tabs,
Params / Authorization / Headers / Body / Scripts, and the response viewer. The
[keyboard shortcuts](shortcuts.md) are the same.

A raw JSON body is checked as you type: if it's broken, such as a trailing comma after the last
field, a line above the editor says what is wrong and where ("trailing comma (line 4, column
1)"). `{{variables}}` count as values, with or without quotes. The request still sends as it is.

## What carries over

| From Postman | In Apiferry |
|---|---|
| Collections, folders, requests, in the same order | Yes |
| Params, headers, bodies (raw, form-data, x-www-form-urlencoded, binary, GraphQL) | Yes |
| Path variables (`/users/:id`) | Yes |
| Descriptions (Markdown) | Yes |
| Saved examples | Yes |
| Collection and folder variables, environments | Yes |
| Globals | Yes, as an environment |
| Auth: Bearer, Basic, API key, OAuth 2.0, Digest, AWS Signature, and "inherit from parent" | Yes |
| Other auth types (NTLM, Hawk, Akamai EdgeGrid, JWT...) | Kept in the file so they survive a round trip, but not used when sending. Set the auth by hand |
| Pre-request and test scripts, at collection, folder and request level | Yes. See [scripts](#scripts) below |
| Very old collections (v1) | Export them again from Postman as **Collection v2.1** |
| Monitors, mock servers, published documentation | Not in the export. Set them up again in Apiferry ([monitors](cli.md#monitors-scheduled-runs-on-the-server), [published docs](api-docs.md)) |
| Newman in CI | `apiferry-server run` takes the same options ([command line](cli.md)) |

## Scripts

Pre-request and Post-response (test) scripts run as they are. The usual things all work:

```js
pm.test("Status is 200", () => pm.response.to.have.status(200));
const body = pm.response.json();
pm.expect(body.items).to.be.an("array").that.is.not.empty;
pm.environment.set("token", body.token);
```

`pm.environment`, `pm.collectionVariables`, `pm.globals`, `pm.variables`, `pm.request`, `pm.response`,
`pm.sendRequest`, `pm.expect`, `pm.cookies`, `pm.visualizer`, `pm.execution.setNextRequest`, `pm.require`,
`pm.vault`, `CryptoJS`, `atob` / `btoa` and the old `postman.*` and `tests[...]` forms are supported.

Not available yet: lodash (`_`), `cheerio`, `moment`, `xml2Json` and `tv4`. A script that uses them stops
with an error that says what is missing. The full list is in [Scripts](scripting.md).

## Coming from somewhere else

- **Insomnia** (v4 JSON, v5 YAML), **Hoppscotch**, **OpenAPI / Swagger** (JSON or YAML, a file or a link
  to any API docs page), **HAR** files and **cURL** commands import the same way: **Import**, then drop or
  paste.
- **Apidog:** see [Moving from Apidog](from-apidog.md).

## Going back

Apiferry exports in Postman's format too: a collection's menu → **Export**, or
**Settings → Data → Export all data**. Nothing locks you in.
