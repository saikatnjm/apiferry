# Settings

## Desktop app

Open **Settings** with **Ctrl+,** (Cmd+, on macOS) or the gear button in the top bar. Changes are kept at
once. There is nothing to save.

### General

| Setting | What it does | Default |
|---|---|---|
| Request timeout | How long to wait for a response before giving up | 60 seconds |
| Largest response | Bigger responses are refused, so a huge download can't fill memory (1 to 50 MB) | 50 MB |
| Check SSL certificates | Stop when a server's certificate isn't valid. Turn off only for test servers | On |
| Follow redirects | Go to the new address on 3xx answers, up to 10 times | On |
| Send no-cache header | Add `Cache-Control: no-cache` so servers and proxies answer fresh | Off |
| Send a request token header | Add a random `Apiferry-Token` header to each request | Off |
| Trim keys and values in request body | Remove spaces around form-data and x-www-form-urlencoded keys and values | Off |
| Response beside the request | Two panes side by side instead of one above the other (also **Ctrl+Alt+V**) | Off |

A request can change some of these for itself in its own **Settings** tab.

### Themes

**Dark**, **Light** or **Ferrous** (a rust-iron and steel look).

### Shortcuts

The list of [keyboard shortcuts](shortcuts.md).

### Data

- **Export all data** saves every collection and environment of the workspace in one file, in Postman's
  data format. Any Apiferry, and Postman, can import it.
- **Import** opens the [Import](switch-from-postman.md#2-import-into-apiferry) dialog.
- **Back up to Git** (off by default): a history of your personal workspaces in a Git folder,
  optionally pushed to a private repository, with secrets left out. See
  [Back up to Git](single-user.md#back-up-to-git).

### Certificates

- **CA certificates:** trust servers signed by your own certificate authority. Pick a PEM file with one or
  more certificates.
- **Client certificates:** sent to servers that ask who you are (mutual TLS). One per host; the port is
  optional. Pick the certificate and its private key (PEM).

### Proxy

Where HTTP requests go out: the system proxy (`HTTP_PROXY`, `HTTPS_PROXY`, `NO_PROXY`), no proxy, or a proxy
you type in, with an optional username, password and a list of hosts to skip. WebSocket, gRPC and MQTT
connect directly.

### About

The version, the licence (MIT), and what it is built with.

## Web app

Open **Settings** (the gear in the top bar). Besides request, theme, proxy and certificate settings like the
desktop app's, it has:

- **Autosave:** off by default. When on, changes save by themselves after a delay you choose. See
  [Teams and workspaces](teams.md#autosave).
- **Team updates:** a system notification and a sound when a teammate posts one.
- **AI / MCP and API tokens:** tokens for [AI assistants](mcp.md) and scripts that call the server.
- **For the server's admin:** switching team updates on, [sign-in methods](sign-in.md), and the audit log.
  Admins can also turn on a [Git backup of every team workspace](self-hosting.md#back-up-to-git-optional).
  Accounts and password resets are in the user menu, under **Server admin** (desktop) or **Users (admin)** (browser).
  See [Forgot your password?](teams.md#forgot-your-password).

## Team server

The server is set with command-line flags or environment variables: port, address, data folder, and who may
create accounts and teams. See [Self-hosting: options](self-hosting.md#options).
