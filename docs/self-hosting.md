# Self-hosting Apiferry

The team server is one program, `apiferry-server`, with the web app built in. Everything is stored in one
SQLite file. There is no database server, no Redis, no Node.js, and no account with us. It is free (MIT)
and uses about 10 MB of memory while idle.

You need it **only to share with a team**. Working alone? See [Using it alone](single-user.md).

To install it, see [Install: team server](install.md#team-server). This page is about running it for real.

**No server machine?** One person's desktop app can be the team server: see
[Host a team on this PC](#host-a-team-on-this-pc).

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

## Host a team on this PC

For offices without a server: one person's Apiferry desktop app runs the team server, and
everyone on the same network connects to it. Nothing extra to install.

1. In the desktop app: workspace menu → **Host a team on this PC** (or, on the sign-in screen,
   **No server? Host a team on this PC**).
2. The first time, create the admin account (no setup code is needed on this PC). The system may
   ask once to allow Apiferry on the network: allow it for private networks.
3. A **Hosting** chip appears at the top. Click it to copy the address teammates use, like
   `http://192.168.1.20:8080`, then invite them (**Members & invites** → **Copy message for them**).

Good to know:

- It works while this PC is on and Apiferry is open. Closing the app stops it for everyone; the
  data stays and comes back next time. Tick **Settings → General → Start hosting when Apiferry
  opens** so it starts by itself.
- It uses port 8080. If another program has it, the next free port is used and kept, so the
  address doesn't change again.
- Its data is a folder of its own (`team-host` next to the app's data), apart from your private
  "This computer" data. Linux: `~/.local/share/apiferry-native/team-host`, macOS:
  `~/Library/Application Support/apiferry-native/team-host`, Windows:
  `%LOCALAPPDATA%\apiferry-native\team-host`.
- It is the same server as `apiferry-server`, so moving to a real server later is a copy: stop
  hosting, copy `apiferry.db` from that folder into the server's data folder, start the server.
- Back it up like any server: copy `apiferry.db` while hosting is stopped.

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

### In the office and outside, both at once

Keep the server listening on the office network (the default `--host 0.0.0.0`) **and** put a
tunnel or proxy in front of it for people outside. The app then picks the way by itself:

- **In the office** it talks to the server straight over the office network. Nothing goes
  through the tunnel, and chat and sync are near-instant. The status bar says
  "Online · office network".
- **Outside** it uses the public address (the tunnel). A laptop that moves between the two
  switches on its own: when a connection drops, and every two minutes while it is outside.
- **It only uses the office address when that really is your server.** After sign-in the server
  gives each person a key of their own. On the office network the app asks for proof of that key
  before it sends its session there. The server answers that check only on the local network,
  never through a tunnel or proxy. Another machine at the same address on some other network
  gets nothing.
- Sign in with either address. Someone who signed in with the office address also gets the
  public one, once the server has seen it through the tunnel (any signed-in visit through it).
- Inside the office the traffic is plain HTTP, as on any office network. Keep port 8080 closed to
  the internet on the router; only the tunnel should reach it from outside.

### Safety checklist for a public server

- Keep `--allow-signup` **off**. Use invite links.
- Use HTTPS (A, B or C). Passwords and tokens must not cross the internet as plain HTTP.
- Listen on `127.0.0.1` when a proxy or tunnel is in front and nobody uses the office network
  address (see "In the office and outside" above otherwise).
- Built in: argon2 password hashing, sign-in throttling (10 failures per 15 minutes), session tokens stored
  only as hashes, all sessions signed out on a password change, an audit log for admins.
- When someone clicks **Send** in the web app, the server sends the request, so it can reach the server's own
  network. If that matters, have people use the desktop app, which sends requests from their own PC.

## Backups

Everything is in `apiferry.db` in the data folder (the `data:` line). Copy it while the server is stopped,
or while it runs with `sqlite3 apiferry.db ".backup backup.db"`.
Files and snippets shared in team chat are stored in it too (files up to 10 MB each, snippets up
to 256 KB), so it grows with them; deleting the message deletes its file.

Docker: `docker run --rm -v apiferry-data:/data -v "$PWD":/backup alpine cp /data/apiferry.db /backup/`
(stop the container first).

### Back up to Git (optional)

**Server admin → Server → Back up to Git** (browser app: the admin settings). Off by default; needs
Git installed on the server machine.

- Pick a folder on the server machine. Every team workspace is written there as readable files,
  one per collection and environment, under `team/workspace/`, and committed about 15 seconds
  after changes stop (and once when the server starts). Personal workspaces are not included.
- **Push to** (optional): a private repository. Pushing uses the Git sign-in of the account that
  runs the server (an SSH key or a saved login) and never waits for a password; a failed push is
  shown on the page and in the audit log, and the backup is still committed.
- Tokens, passwords and secret variables are written empty unless you tick **Include tokens,
  passwords and secret variables**.
- To restore a collection or environment, **Import** its file.

This is a readable history of your team's requests. Keep backing up `apiferry.db` as well: it
holds accounts, teams, roles and history that the Git files don't.

## Updating

- **One-line installer:** run it again.
- **Docker Compose:** `docker compose pull && docker compose up -d`.
- **By hand:** stop the server, replace the program, start it again.

The database upgrades itself. Before an upgrade that changes its layout, the server saves a copy next to it
(for example `apiferry.db.before-workspaces`). Delete it once you are happy.
