# dev.to: practical how-to

Ready to post (checked 2026-12-17: Hashnode link already filled in, all links and installers return 200). Not published yet.

## Steps

1. Publish the Hashnode article first. Copy its address.
2. In the text below, replace every `https://njmsaikat.hashnode.dev/free-self-hosted-postman-alternative-rust` (there are two) with that address.
3. In dev.to's editor, click "Add a cover image" and upload `images/cover-hashnode-devto-1600x840.png`.
4. dev.to → New post → switch to the Markdown editor, paste everything below the line, check the preview, then change `published: false` to `true`.
5. dev.to allows at most 4 tags; this has 4.

========== COPY FROM THE NEXT LINE (front matter included) ==========

---
title: "A free, self-hosted Postman alternative for your team in 5 minutes"
published: false
description: "Set up a free, self-hosted Postman alternative for your team in 5 minutes. Apiferry is open source, written in Rust, and needs no cloud account."
tags: opensource, api, rust, postman
canonical_url: https://njmsaikat.hashnode.dev/free-self-hosted-postman-alternative-rust
---

Sharing API collections with a team usually means one thing: everyone makes an account in somebody's cloud. That is fine until it costs money per seat, or until your API lives on a private network the cloud cannot reach.

Here is another way. In about five minutes you can run your own team server, and everybody on your team uses it with a desktop app that feels a lot like Postman. It is called [Apiferry](https://github.com/saikatnjm/apiferry). It is free, MIT licensed and written in Rust. I am the author, and it is a young project with one main developer, so I will tell you plainly what works and what does not.

(I wrote a longer story about why I built it: [A free, self-hosted Postman alternative in Rust that idles at 79 MB](https://njmsaikat.hashnode.dev/free-self-hosted-postman-alternative-rust))

## What you will have at the end

- A team server on a machine you own (a spare PC, a VPS, a Raspberry Pi).
- A desktop app on each teammate's computer, with live sync.
- Your Postman collections imported.
- No seat limits, no account with us, no cloud.

## Step 1: Start the server (1 minute)

On Linux or macOS:

```bash
curl -fsSL https://saikatnjm.github.io/apiferry/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://saikatnjm.github.io/apiferry/install.ps1 | iex
```

Or with Docker:

```bash
docker run -d --name apiferry --restart unless-stopped \
  -p 8080:8080 -v apiferry-data:/data ghcr.io/saikatnjm/apiferry
```

The installer needs no admin rights. It checks every download against the release's checksums and installs nothing if they do not match. It starts the server and prints two things: the address to open, and a one-time setup code. With Docker, run `docker logs apiferry` to see the code.

The server is one program and one SQLite file. It uses about 10 MB of memory when idle (9.2 MB in my measurement, with no one connected). There is no database server, no Redis and no Node.js to set up.

## Step 2: Make the admin account (1 minute)

Open the address in your browser. Enter the setup code, then pick a name and password. The code is asked for once, so nobody else on the network can claim your server first.

Keep sign-up switched off (it is the default) and use **invite links** to add people. That way strangers who can reach the server cannot make accounts.

## Step 3: Install the desktop app (1 minute)

On each computer:

```bash
curl -fsSL https://saikatnjm.github.io/apiferry/app.sh | sh        # Linux, macOS
```

```powershell
irm https://saikatnjm.github.io/apiferry/app.ps1 | iex             # Windows
```

Open **Apiferry**, choose to connect to a team server, and paste the address (or an invite link). Working alone? Pick **This computer** instead. That runs a small server inside the app, and nothing leaves your PC.

## Step 4: Bring your collections from Postman (1 minute)

In Postman:

1. Open a collection's **...** menu and choose **Export**, then **Collection v2.1**.
2. Do the same for your environments. Or use **Settings → Data → Export data** to get everything at once.

In Apiferry, press **Ctrl+O** and drop the files in. It shows what it found (collections, requests, environments) before it adds anything. Click **Import**. Everybody in that workspace sees the collections at once.

Folders, params, headers, bodies, variables, environments, saved examples and your `pm.*` scripts come across. A few auth types (NTLM, Hawk, Akamai EdgeGrid, JWT) are kept but not used when sending, so you set them by hand. Monitors, mock servers and published docs are not in Postman's export. The [full list](https://github.com/saikatnjm/apiferry/blob/main/docs/switch-from-postman.md) is in the docs.

## Step 5: Invite your team (1 minute)

Create a team, make a workspace (open to the team, or private to chosen people), and send an **invite link**. Roles are Owner, Admin, Editor and Viewer. You can also give one person Editor or Viewer on a single collection.

From then on:

- Every save reaches teammates at once (about 2.3 ms median on my test setup).
- If two people change the same request, the second one is asked which version to keep. Nothing is overwritten silently.
- Each request has a history you can restore from, and you can leave comments on it.
- Admins get an audit log.

## Two things teams ask about

**"Our server is in the office. How do people work from home?"** Put a tunnel in front of it (Cloudflare Tunnel, Caddy or a VPN) and use HTTPS for the public address. Since version 0.2.12 the app picks the right route by itself: the direct office route when you are in the office, the public address when you are not.

**"Where do secrets go?"** Tokens and passwords you keep in the Vault stay on your own computer. They are never sent to the server, shared with the team or exported. Backups leave secrets empty unless you tick the option to include them.

## How light is it?

I measured it, because "lightweight" is cheap to say. On one old PC (Intel i5-7400, 8 GB, Ubuntu), with the whole process tree counted after 30 seconds idle:

| | Apiferry 0.2.12 | Postman 11.71.7 |
|---|---|---|
| Memory at idle | 79 MB | 599 MB |
| Time until ready | 0.10 s | 9.3 s |
| Installed size | 18 MB | 653 MB |

Windows and macOS are not measured yet, and Apiferry has fewer features than Postman, which is part of why it is small. The [benchmarks page](https://saikatnjm.github.io/apiferry/benchmarks.html) has every number, the method and the scripts, so you can repeat it.

## What is not there yet

- It is young. One main developer, no company, no support contract.
- Postman still has Flows, a public API network, cloud-run monitors and many integrations.
- macOS and Windows builds are not signed yet, so the first start may show a warning.
- Some script libraries (lodash, moment, cheerio) are not in the script engine yet.

## Try it and tell me what breaks

- Site: https://saikatnjm.github.io/apiferry/
- Code: https://github.com/saikatnjm/apiferry

If something is confusing or missing, open an issue. I read all of them. If it saves you time, a star on the repo helps others find it.
