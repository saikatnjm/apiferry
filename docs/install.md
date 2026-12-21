# Install Apiferry

There are two parts. Most people only need the first.

- **The desktop app.** Works on its own: your requests stay on your computer. It can also join a team server.
- **The team server.** Only needed to share collections with a team. One program, or one Docker container.

Both are free (MIT). Nothing needs admin rights.

## Desktop app

### One line

Linux or macOS, in a terminal:

```bash
curl -fsSL https://saikatnjm.github.io/apiferry/app.sh | sh
```

Windows, in PowerShell:

```powershell
irm https://saikatnjm.github.io/apiferry/app.ps1 | iex
```

Then open **Apiferry** from your app menu (Start menu on Windows, Launchpad on macOS). Pick **This computer**
to work alone, or type your team server's address.

What the installer does:

1. Picks the right file for your system from the [latest release](https://github.com/saikatnjm/apiferry/releases/latest).
2. Checks it against the release's `SHA256SUMS`. If the check fails, nothing is installed.
3. Installs it for you only, without admin rights:
   - **Linux:** `~/.local/bin/apiferry`, plus a menu entry and an icon. Another folder: `APIFERRY_DIR=/some/dir`.
   - **macOS:** `/Applications/Apiferry.app` (or `~/Applications` if you can't write to `/Applications`).
   - **Windows:** `%LOCALAPPDATA%\Programs\Apiferry\Apiferry.exe`, plus Start menu and desktop shortcuts.

**Update:** when your team server runs a newer Apiferry, an **Update to x.y.z** button appears in the
top bar (and on the sign-in screen). It installs that same version in the background, then
**Restart to update** opens it: your tabs and data stay. It works on every system: Windows and
macOS run the one-line installer (a copy run from Downloads or a disk image moves to the usual
place), a `.deb` install downloads the new package, checks its SHA-256 and installs it after the
system's password prompt, and any other Linux copy gets the one-line install. If it can't (no
connection, the password prompt closed), it opens the install page at the update steps for your
system: Windows, macOS, Debian/Ubuntu, Fedora/openSUSE, Arch or other Linux. Turn the button off in
Settings → General → App. Or run the same line again yourself. **Remove:** on Linux and macOS,
`curl -fsSL https://saikatnjm.github.io/apiferry/app.sh | sh -s -- --uninstall`. On Windows, delete
`Apiferry.exe` from the folder above and the Start menu entry. Your saved data is never removed.

The scripts are [scripts/install.sh](../scripts/install.sh) and [scripts/install.ps1](../scripts/install.ps1).
Read them first if you like.

### Download a file instead

From the [latest release](https://github.com/saikatnjm/apiferry/releases/latest):

| System | File |
|---|---|
| Ubuntu 22.04+, Debian 12+, Mint 21+ | `Apiferry-linux-x86_64.deb`, then `sudo apt install ./Apiferry-linux-x86_64.deb` |
| Other Linux (x86_64) | `Apiferry-linux-x86_64.tar.gz`: the program and its icon. Unpack it and run `./apiferry` |
| Windows 10 and 11 (64-bit) | `Apiferry-windows-x64.exe`: one program, nothing to install. Just run it: the first time, it adds Start menu and desktop shortcuts |
| macOS, Apple Silicon (M1 and later) | `Apiferry-macos-aarch64.dmg` |
| macOS, Intel | `Apiferry-macos-x64.dmg` |

Every file is listed in `SHA256SUMS` in the same release.

The macOS and Windows files are not signed with a paid certificate yet, so the system may warn you the first
time. On macOS it says **"Apiferry" Not Opened**: click **Done** (not Move to Trash), then open
**System Settings → Privacy & Security**, scroll to **Security** and click **Open Anyway**. Or run this once in
Terminal, which also fixes "Apiferry is damaged":

```bash
xattr -dr com.apple.quarantine /Applications/Apiferry.app
```

On Windows, if SmartScreen warns, click **More info**, then **Run anyway**. The one-line installers don't trigger these warnings, and from 0.2.7 the app clears the mark itself after that first run, so it doesn't warn again.

On Linux the app needs a desktop session (X11 or Wayland) with OpenGL. Every desktop Linux has one.

### With cargo

Needs [Rust](https://rustup.rs) and a C compiler (`build-essential` on Ubuntu, the Xcode command line tools
on macOS, Visual Studio Build Tools on Windows):

```bash
cargo install --locked --git https://github.com/saikatnjm/apiferry apiferry-native
```

The program is installed as `apiferry-native` in `~/.cargo/bin`.

## Team server

You need the server only to share with a team. Working alone, the desktop app's **This computer** mode has
the server built in.

### One line (Linux, macOS)

```bash
curl -fsSL https://saikatnjm.github.io/apiferry/install.sh | sh
```

On Linux it installs the server, starts it in the background, makes it start again after a reboot, and
prints what to do next:

```
  Apiferry server is running on port 8080. It also starts at boot, before anyone logs in.

  Next: create the admin account.
    On this computer, open  http://localhost:8080  (no code needed)
    From another computer, open  http://192.168.1.10:8080  and type the setup code:  K7MPQ2XR

  Share this address with your team:  http://192.168.1.10:8080
```

Where things go:

| You run it as | Program | Data | Service |
|---|---|---|---|
| Your normal user | `~/.local/bin/apiferry-server` | `~/.local/share/apiferry` | `systemctl --user ... apiferry` |
| root (for example `curl ... \| sudo sh`) | `/usr/local/bin/apiferry-server` | `/var/lib/apiferry` | `systemctl ... apiferry` |

On macOS, or on Linux without systemd, it installs the program and tells you to start it with
`apiferry-server`. Data then goes to `~/Library/Application Support/Apiferry` (macOS) or
`~/.local/share/apiferry` (Linux).

Options go after `sh -s --`, for example `curl -fsSL https://saikatnjm.github.io/apiferry/install.sh | sh -s -- --port 9000`:

| Option | What it does |
|---|---|
| `--port N` | Listen on port N instead of 8080 |
| `--no-service` | Only install the program. Start it yourself with `apiferry-server` |
| `--uninstall` | Stop and remove the service and the program. Your data is kept |

Run the same line again to update. The service restarts with the new version and your data stays.
The script is [site/install.sh](../site/install.sh).

### One line (Windows)

In PowerShell:

```powershell
irm https://saikatnjm.github.io/apiferry/install.ps1 | iex
```

It installs `apiferry-server.exe` to `%LOCALAPPDATA%\Programs\Apiferry`, adds it to your PATH and to the
Start menu (**Apiferry Server**), and starts it in its own window. That window shows the address to share
and the setup code. Keep it open while your team uses the server. To let other PCs in, allow the port
through the firewall once, in an admin PowerShell:

```powershell
New-NetFirewallRule -DisplayName Apiferry -Direction Inbound -Protocol TCP -LocalPort 8080 -Action Allow
```

To run it in the background when nobody is logged in, see [self-hosting](self-hosting.md#start-it-with-the-computer).

### Docker

```bash
docker run -d --name apiferry --restart unless-stopped -p 8080:8080 -v apiferry-data:/data ghcr.io/saikatnjm/apiferry
docker logs apiferry          # shows the setup code
```

Open `http://<this machine's address>:8080` and create the admin account with the setup code. In Docker the
code is always asked for, even on the same machine. The `team:` address in the log is the container's own
address, so share your machine's address instead.

Or with Docker Compose, in an empty folder:

```bash
curl -fsSLO https://saikatnjm.github.io/apiferry/docker-compose.yml
docker compose up -d
docker compose logs apiferry  # shows the setup code
```

The image runs on x86_64 and ARM (Raspberry Pi 4 and 5). Data lives in the `apiferry-data` volume.
**Update:** `docker compose pull && docker compose up -d` (or pull the image and re-create the container).

### Download the program instead

Download `apiferry-server-<system>` from the [latest release](https://github.com/saikatnjm/apiferry/releases/latest)
and run it:

| System | File |
|---|---|
| Linux x86_64 (any distro) | `apiferry-server-x86_64-unknown-linux-musl` |
| Linux ARM 64-bit (Raspberry Pi 4 and 5, ARM servers) | `apiferry-server-aarch64-unknown-linux-musl` |
| Windows | `apiferry-server-x86_64-pc-windows-msvc.exe` |
| macOS, Apple Silicon | `apiferry-server-aarch64-apple-darwin` |
| macOS, Intel | `apiferry-server-x86_64-apple-darwin` |

## The first start

A new server has no accounts. The first account becomes the admin.

1. Open the server's address. You see **Create the admin account**.
2. Enter your name, email and a password.
3. Opened on the server's own computer (`http://localhost:8080`)? No code is needed. From any other
   computer, type the **setup code**. It stops a stranger on your network from claiming a new server.

Where to find the setup code:

| How you run it | Command |
|---|---|
| One-line installer | It is printed at the end |
| `apiferry-server` in a terminal | It is printed when the server starts |
| Service, normal user | `apiferry-server --setup-code` |
| Service, root | `sudo apiferry-server --setup-code --data /var/lib/apiferry` |
| Docker | `docker logs apiferry`, or `docker exec apiferry apiferry-server --setup-code` |

The code stays the same across restarts until the admin account exists, then it is gone.

Next: add your team. See [Teams and workspaces](teams.md). Putting the server on the internet:
[Self-hosting and HTTPS](self-hosting.md).

## Go back to an older version

Any release from v0.2.1 on can be installed again, and your data stays: since v0.2.1 the server's
database only gained a new table (`ai_clients`), which older servers ignore. Back up the server's data
folder first anyway. Change `v0.2.11` to the version you want, from the
[list of releases](https://github.com/saikatnjm/apiferry/releases).

```sh
# desktop app, Linux and macOS
curl -fsSL https://saikatnjm.github.io/apiferry/app.sh | APIFERRY_URL=https://github.com/saikatnjm/apiferry/releases/download/v0.2.11 sh
# desktop app, .deb
cd /tmp && curl -fLO https://github.com/saikatnjm/apiferry/releases/download/v0.2.11/Apiferry-linux-x86_64.deb && sudo apt install --allow-downgrades ./Apiferry-linux-x86_64.deb
# team server, Linux and macOS
curl -fsSL https://saikatnjm.github.io/apiferry/install.sh | APIFERRY_URL=https://github.com/saikatnjm/apiferry/releases/download/v0.2.11 sh
```

```powershell
# Windows: desktop app (app.ps1) or team server (install.ps1)
$env:APIFERRY_URL='https://github.com/saikatnjm/apiferry/releases/download/v0.2.11'; irm https://saikatnjm.github.io/apiferry/app.ps1 | iex
```

Docker: use a version tag instead of `latest`, for example `ghcr.io/saikatnjm/apiferry:v0.2.11`.

## Build from source

```bash
git clone https://github.com/saikatnjm/apiferry && cd apiferry

# desktop app -> crates/native/target/release/apiferry-native
cd crates/native && cargo build --release && cd ../..

# team server -> target/release/apiferry-server (the web app is built into it)
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
./scripts/build-web.sh
cargo build --release -p apiferry-server
```

More in [CONTRIBUTING.md](../CONTRIBUTING.md).
