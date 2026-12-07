# Roadmap

## v0.1 — core (in progress)
- Postman-style UI: sidebar (Collections / Environments / History), request tabs, method + URL + Send/Save, Params / Authorization / Headers / Body, response viewer (Pretty / Raw / Headers, status, time, size)
- Collections with nested folders, environments, `{{variables}}`, auth inheritance
- Import: Postman v2.0/v2.1 collections, environments and data dumps; Insomnia v4 JSON; Hoppscotch; OpenAPI 3 / Swagger 2 JSON files. Export: Postman v2.1
- Self-hosted server: users, teams with roles (owner / admin / editor / viewer), unlimited members
- Real-time sync: every save goes to all team members at once over WebSocket; conflict detection by revision
- Web app + desktop app (Windows, Linux, macOS) from one Rust codebase

## Queued (requested, after core)
- Import an OpenAPI / Swagger spec **from a link** (spec URL or a Swagger UI page: auto-discover `/v3/api-docs`, `/swagger/v1/swagger.json`, `/openapi.json`, ...); re-sync a collection from its spec link
- OpenAPI YAML files; Insomnia v5 YAML
- Apidog direct import (today: export from Apidog as Postman v2.1 or OpenAPI)

## Later
- Pre-request and test scripts (imported scripts are kept, not run yet)
- Cookies manager, file upload fields, binary bodies
- Collection runner, code snippets (curl, fetch, ...)
- WebSocket / GraphQL schema / gRPC requests
