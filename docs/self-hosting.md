# Self-hosting Apiferry

The team server is one program, `apiferry-server`, with the web app built in. Everything is stored in one
SQLite file. There is no database server, no Redis, no Node.js, and no account with us. It is free (MIT)
and uses about 10 MB of memory while idle.

You need it **only to share with a team**. Working alone? See [Using it alone](single-user.md).

To install it, see [Install: team server](install.md#team-server). This page is about running it for real.

## Options

| Flag | Env var | Default | Meaning |
|---|---|---|---|
| `--port` | `APIFERRY_PORT` | `8080` | The port to listen on |
| `--host` | `APIFERRY_HOST` | `0.0.0.0` | The address to listen on. Use `127.0.0.1` behind a reverse proxy or tunnel |
| `--data` | `APIFERRY_DATA` | a folder for your user¹ | The folder for `apiferry.db` |
| `--allow-signup` | `APIFERRY_ALLOW_SIGNUP` | off | Let anyone who can reach the server make an account (invite links work without it) |
| | `APIFERRY_USERS_CREATE_TEAMS` | on | Let people who are not admins create teams |
| `--setup-code` | | | Print the first-run setup code and exit |

¹ `./apiferry-data` if that folder exists where you start the server. Otherwise Linux
`~/.local/share/apiferry`, macOS `~/Library/Application Support/Apiferry`, Windows `%LOCALAPPDATA%\Apiferry`.

When it starts, it prints the data folder, the local address, the address to share with your team, and
(on a new server) the setup code:

```
  Apiferry server 0.1.0
  data:   /home/you/.local/share/apiferry
  local:  http://localhost:8080
  team:   http://192.168.1.10:8080   <- share this with your team

  First run: open the link above and create the admin account.
  Setup code: K7MPQ2XR   (asked for once, so nobody else can claim this server)
```

## Start it with the computer

**Linux:** the [one-line installer](install.md#one-line-linux-macos) already sets up a systemd service.
To write one yourself:

```ini
# /etc/systemd/system/apiferry.service
[Unit]
Description=Apiferry server
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=/usr/local/bin/apiferry-server --data /var/lib/apiferry
DynamicUser=yes
StateDirectory=apiferry
Restart=on-failure

[Install]
WantedBy=multi-user.target
```

```bash
sudo systemctl enable --now apiferry
sudo apiferry-server --setup-code --data /var/lib/apiferry
```

**Windows:** open Task Scheduler, **Create Task**, trigger **At startup**, action: start
`%LOCALAPPDATA%\Programs\Apiferry\apiferry-server.exe`. Tick **Run whether user is logged on or not**.
Or run it as a Windows service with [NSSM](https://nssm.cc).

**macOS:** add `apiferry-server` to **System Settings → General → Login Items**, or use Docker.

**Docker:** `--restart unless-stopped` (already in the Compose file) starts it with Docker.

## Bring your team in

1. Create a team: **Workspaces → Create team**.
2. In the team's **Members & invites**, either type a teammate's email and pick a role, or create an
   **invite link** and send it. A link works for 7 days and up to 25 people.
3. Teammates open the server's address in a browser, or type it in the desktop app.

Roles are Owner, Admin, Editor (can change requests) and Viewer (read-only, can still send). The details,
including team updates and private workspaces, are in [Teams and workspaces](teams.md). Single sign-on and
LDAP are in [Sign-in methods](sign-in.md).

## Put it on the internet with HTTPS (free)

Pick one. All three give you a real HTTPS certificate at no cost.

### A. Cloudflare Tunnel (no open ports, no public IP needed)

Works from an office PC behind a router. Needs a free Cloudflare account and a domain on Cloudflare, or use
a quick `trycloudflare.com` address for testing.

```bash
apiferry-server --host 127.0.0.1
cloudflared tunnel --url http://localhost:8080          # quick test, random address
```

For a fixed address: `cloudflared tunnel login`, `cloudflared tunnel create apiferry`,
`cloudflared tunnel route dns apiferry api.example.com`, then run it with a config that maps
`api.example.com` to `http://localhost:8080`. Live sync (WebSockets) works through the tunnel.

### B. Caddy (a server with a public IP)

Caddy gets and renews Let's Encrypt certificates by itself.

```
# /etc/caddy/Caddyfile
api.example.com {
    reverse_proxy 127.0.0.1:8080
}
```

```bash
sudo systemctl reload caddy
```

### C. Tailscale or another VPN (private, team only)

Install Tailscale on the server and on each teammate's PC (free for small teams). Share
`http://<server-name>:8080`, or run `tailscale serve --bg 8080` for HTTPS inside your tailnet.
Nothing is open to the public internet.

### Safety checklist for a public server

- Keep `--allow-signup` **off**. Use invite links.
- Use HTTPS (A, B or C). Passwords and tokens must not cross the internet as plain HTTP.
- Listen on `127.0.0.1` when a proxy or tunnel is in front.
- Built in: argon2 password hashing, sign-in throttling (10 failures per 15 minutes), session tokens stored
  only as hashes, all sessions signed out on a password change, an audit log for admins.
- When someone clicks **Send** in the web app, the server sends the request, so it can reach the server's own
  network. If that matters, have people use the desktop app, which sends requests from their own PC.

## Backups

Everything is in `apiferry.db` in the data folder (the `data:` line). Copy it while the server is stopped,
or while it runs with `sqlite3 apiferry.db ".backup backup.db"`.

Docker: `docker run --rm -v apiferry-data:/data -v "$PWD":/backup alpine cp /data/apiferry.db /backup/`
(stop the container first).

## Updating

- **One-line installer:** run it again.
- **Docker Compose:** `docker compose pull && docker compose up -d`.
- **By hand:** stop the server, replace the program, start it again.

The database upgrades itself. Before an upgrade that changes its layout, the server saves a copy next to it
(for example `apiferry.db.before-workspaces`). Delete it once you are happy.
