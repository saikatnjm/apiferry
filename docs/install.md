# Installing Apiferry: all the ways

The short version is in the [README](../README.md#install): one line for the desktop app, one line for
the team server. This page has the other ways, and what the one-line installers do.

## Desktop app

### What the one-line installer does

```bash
curl -fsSL https://saikatnjm.github.io/apiferry/app.sh | sh        # Linux, macOS
```
```powershell
irm https://saikatnjm.github.io/apiferry/app.ps1 | iex             # Windows (PowerShell)
```

1. Picks the file for your system from the [latest release](https://github.com/saikatnjm/apiferry/releases/latest).
2. Checks it against the release's `SHA256SUMS`. If the check fails, nothing is installed.
3. Installs it, without admin rights:
   - **Linux:** `~/.local/bin/apiferry`, plus a menu entry and an icon. Another folder: `APIFERRY_DIR=/some/dir`.
   - **macOS:** `/Applications/Apiferry.app` (or `~/Applications` if you can't write to `/Applications`).
   - **Windows:** `%LOCALAPPDATA%\Programs\Apiferry\Apiferry.exe`, plus a Start menu entry.

Run the same line again to update. To remove it: `curl -fsSL https://saikatnjm.github.io/apiferry/app.sh | sh -s -- --uninstall`
(Windows: delete the folder above and the Start menu entry). Your saved data is never removed.

The scripts are [scripts/install.sh](../scripts/install.sh) and [scripts/install.ps1](../scripts/install.ps1). Read
them first if you like.

### Download a package instead

From the [latest release](https://github.com/saikatnjm/apiferry/releases/latest):

| System | File |
|---|---|
| Ubuntu 22.04+, Debian 12+, Mint 21+ | `Apiferry-linux-x86_64.deb` (`sudo apt install ./Apiferry-linux-x86_64.deb`) |
| Other Linux (x86_64) | `Apiferry-linux-x86_64.tar.gz`: one program and its icon, run `./apiferry` |
| Windows 10/11 (64-bit) | `Apiferry-windows-x64.exe`: one program, nothing to install, just run it |
| macOS, Apple Silicon | `Apiferry-macos-aarch64.dmg` |
| macOS, Intel | `Apiferry-macos-x64.dmg` |

Every file is listed in `SHA256SUMS` in the same release.

The macOS and Windows builds are not signed with a paid certificate yet. macOS: the first time, right-click
the app and choose **Open**. Windows: if SmartScreen warns, click **More info**, then **Run anyway**. The
one-line installers don't hit these warnings.

Linux: the app needs a desktop session (X11 or Wayland) with OpenGL, which every desktop Linux has.

### With cargo

Needs [Rust](https://rustup.rs) and a C compiler (`build-essential` on Ubuntu, Xcode command line tools on
macOS, Visual Studio Build Tools on Windows):

```bash
cargo install --locked --git https://github.com/saikatnjm/apiferry apiferry-native
```

This installs the program as `apiferry-native` in `~/.cargo/bin`. A plain `cargo install apiferry` will
work once the crates are published on crates.io (not yet).

### Build from source

```bash
git clone https://github.com/saikatnjm/apiferry && cd apiferry/crates/native
cargo build --release          # -> target/release/apiferry-native
```

## Team server

You need the server only to share collections with a team. Working alone, the desktop app's
**This computer** mode has the server built in.

### Docker

```bash
docker run -d --name apiferry -p 8080:8080 -v apiferry-data:/data ghcr.io/saikatnjm/apiferry
docker logs apiferry          # shows the address to share and the one-time setup code
```

Or with Compose, from a clone of this repository (builds the image locally): `docker compose up -d`.

### One-line installer (no Docker)

```bash
curl -fsSL https://saikatnjm.github.io/apiferry/install.sh | sh                 # Linux, macOS
curl -fsSL https://saikatnjm.github.io/apiferry/install.sh | sh -s -- --service # Linux: also start it on boot
```
```powershell
irm https://saikatnjm.github.io/apiferry/install.ps1 | iex                       # Windows
```

It installs `apiferry-server` (Linux: `~/.local/bin`, Windows: `%LOCALAPPDATA%\Programs\Apiferry`), after the
same checksum check. Then run `apiferry-server`, open the address it prints and create the admin account
with the setup code it prints.

Or download `apiferry-server-<system>` from the [latest release](https://github.com/saikatnjm/apiferry/releases/latest)
and run it. Options, running it as a service, HTTPS and backups: [self-hosting.md](self-hosting.md).

### Build the server from source

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
./scripts/build-web.sh                         # web UI -> crates/server/web-dist
cargo build --release -p apiferry-server       # -> target/release/apiferry-server
```
