# Moving from Apidog

Apidog can export a project in formats Apiferry imports. Your requests, folders, examples
and environments come across; nothing has to be retyped.

## 1. Export from Apidog

In Apidog, use the project's data export and choose one of these formats:

- **Postman Collection v2.1**: best for requests you send by hand. You get folders, requests
  with their params, headers, bodies and auth, and the saved examples. Export environments
  the same way, if offered, as Postman environments.
- **OpenAPI 3** (JSON or YAML): best when the project is API-design first. Every endpoint
  becomes a request, grouped by tag, with example bodies from the schemas. Apiferry can keep
  it in step later: **Re-sync from API spec** in the collection menu reads the spec again from its URL.

Export the whole project unless you want only part of it.

## 2. Import into Apiferry

**Import** (top left, or Ctrl+O), then drop the file or paste its text. The format is detected.
Postman exports keep pre-request and test scripts. They run with the same `pm.*` API as in
Postman, and most Apidog scripts written in that style run unchanged.

## What to check afterwards

- **Environments**: if Apidog's export had none, make one under Environments and add the
  base URL and tokens your requests use as `{{variables}}`.
- **Apidog-only script helpers**: scripts that call Apidog-specific objects (anything not
  `pm.*`) need a small change. Shared code can become a package: see Packages in
  [cli.md](cli.md).
- **Secrets**: tokens are exported as they were stored. Move personal secrets to the Vault
  (`{{vault:name}}`) so they stay on your computer.
- **Tests in CI**: `apiferry-server run <collection.json>` runs the imported collection from the
  command line ([cli.md](cli.md)).
