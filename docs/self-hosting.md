# Self-hosting Apiferry

Apiferry is one program (`apiferry-server`) with the web app built in. It stores everything
in one SQLite file. No database server, no Redis, no Node, no account with us. Free forever (MIT).

You need the server **only for team sync**. Working alone? See [Using it alone](single-user.md).

## 1. Start the server

### Single binary (Linux, Windows, macOS)

```bash
./apiferry-server
```

```
  Apiferry server 0.1.0
  data:   /home/you/.local/share/apiferry
  local:  http://localhost:8080
  team:   http://192.168.1.10:8080   <- share this with your team
  Setup code: K7MPQ2XR   (asked for once, so nobody else can claim this server)
```

Open the link, create the first account (it becomes the admin) and type the **setup code**
printed in the console. The code stops a stranger on your network from claiming a fresh server.

### Docker

```bash
docker compose up -d                  # or:
docker run -d -p 8080:8080 -v apiferry-data:/data --name apiferry apiferry
docker logs apiferry | grep "Setup code"
```

### Options

| Flag | Env var | Default | Meaning |
|---|---|---|---|
| `--port` | `APIFERRY_PORT` | `8080` | Port to listen on |
| `--host` | `APIFERRY_HOST` | `0.0.0.0` | Address to listen on. Use `127.0.0.1` behind a reverse proxy or tunnel |
| `--data` | `APIFERRY_DATA` | per-user folder¹ | Folder for `apiferry.db` |
| `--allow-signup` | `APIFERRY_ALLOW_SIGNUP` | off | Let anyone create an account (invite links work without it) |
| | `APIFERRY_USERS_CREATE_TEAMS` | on | Let non-admins create teams |

¹ `./apiferry-data` if that folder exists where you start the server; otherwise Linux `~/.local/share/apiferry`, macOS `~/Library/Application Support/Apiferry`, Windows `%LOCALAPPDATA%\Apiferry`.

### Run it as a service (Linux, systemd)

```ini
# /etc/systemd/system/apiferry.service
[Unit]
Description=Apiferry
After=network.target

[Service]
ExecStart=/opt/apiferry/apiferry-server --data /var/lib/apiferry --host 127.0.0.1
Restart=always
User=apiferry

[Install]
WantedBy=multi-user.target
```

```bash
sudo systemctl enable --now apiferry
journalctl -u apiferry | grep "Setup code"
```

Windows: run `apiferry-server.exe` from Task Scheduler ("At startup"), or as a service with NSSM.

### Backups

Copy `apiferry.db` from the data folder (the `data:` line) (with the server stopped, or use `sqlite3 apiferry.db ".backup b.db"` while it runs).

## 2. Bring your team in

First create a team: **Workspaces → + Create team**. Then, in the team's **Members & invites**
(or **👥 Invite** in the top bar):

- **Add by email (easiest):** type the person's email and pick a role. If they have no account yet,
  one is created and you are shown a temporary password once. Pass it on; they must choose their
  own password at first sign-in. (Making accounts this way is for you, the server's admin. Other
  team owners add people who already have an account, or send an invite link.)
- **Invite link:** pick the role (Viewer, Editor or Admin) and click **Create invite link**. It works
  for 7 days and up to 25 people. Whoever opens it signs in, or creates an account right there,
  and joins the team. Revoke a link at any time.
- **Admin adds users:** user menu → **Users (admin)**. Only the email is needed.
- Roles: Owner, Admin, Editor (can change requests), Viewer (read-only, can still send).
- **Team updates** (a "what I changed" feed with notifications) are off until you switch them on
  in ⚙ Settings.

More: [Teams, workspaces and team updates](teams.md).

## 3. Put it on the internet with HTTPS (all free)

Pick one. All three give you a real HTTPS certificate at no cost.

### A. Cloudflare Tunnel (no open ports, no public IP needed)

Works from an office PC behind NAT. Needs a free Cloudflare account and a domain on Cloudflare
(or use a quick `trycloudflare.com` address for testing).

```bash
apiferry-server --host 127.0.0.1
cloudflared tunnel --url http://localhost:8080          # quick test, random address
```

For a fixed address: `cloudflared tunnel login`, `cloudflared tunnel create apiferry`,
`cloudflared tunnel route dns apiferry api.example.com`, then run it with a config that maps
`api.example.com` to `http://localhost:8080`. WebSockets (live sync) work through the tunnel.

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

### C. Tailscale or another VPN (private, team-only)

Install Tailscale on the server and on each teammate's PC (free for small teams). Share
`http://<server-name>:8080`, or run `tailscale serve --bg 8080` for HTTPS inside your tailnet.
Nothing is exposed to the public internet.

### Safety checklist for a public server

- Keep `--allow-signup` **off**; use invite links.
- Run behind HTTPS (A, B or C). Passwords and tokens must not cross the internet in plain HTTP.
- Listen on `127.0.0.1` when a proxy or tunnel is in front.
- Built in: argon2 password hashing, login throttling (10 failures per 15 min), session tokens stored only as hashes, revoke-all-sessions on password change.
- Server-side "Send" can reach your server's own network. If that matters, have people use the desktop app, which sends requests from their own PC.

## Updating

Stop the server, replace the binary (or `docker compose pull && docker compose up -d`), start it again.
The database upgrades itself. Before an upgrade that changes its layout, the server first saves a
copy next to it (for example `apiferry.db.before-workspaces`), which you can delete once you are happy.
