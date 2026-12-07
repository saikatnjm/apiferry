#!/bin/sh
# Apiferry server installer for Linux and macOS. No root needed.
#
#   curl -fsSL https://saikatnjm.github.io/apiferry/install.sh | sh
#   curl -fsSL https://saikatnjm.github.io/apiferry/install.sh | sh -s -- --service   # Linux: also start on login
#
# Downloads the latest release for your OS and CPU from GitHub, checks its SHA-256,
# and puts it in ~/.local/bin (change with APIFERRY_DIR=/some/dir).
set -eu

REPO="saikatnjm/apiferry"
DIR="${APIFERRY_DIR:-$HOME/.local/bin}"
case "$DIR" in /*) ;; *) DIR="$PWD/$DIR" ;; esac
# the server's own default data folder; same for manual runs and --service
if [ "$(uname -s)" = Darwin ]; then DATA="$HOME/Library/Application Support/Apiferry"
else DATA="${XDG_DATA_HOME:-$HOME/.local/share}/apiferry"; fi
ME="${USER:-$(id -un)}"
SERVICE=0
for a in "$@"; do [ "$a" = "--service" ] && SERVICE=1; done

say() { printf '\033[36m>\033[0m %s\n' "$*"; }
die() { printf '\033[31m✗ %s\033[0m\n' "$*" >&2; exit 1; }

case "$(uname -s)-$(uname -m)" in
  # Linux builds are static (musl): any distro, old or new, glibc or Alpine.
  Linux-x86_64|Linux-amd64)   T=x86_64-unknown-linux-musl ;;
  Linux-aarch64|Linux-arm64)  T=aarch64-unknown-linux-musl ;;
  Darwin-arm64)               T=aarch64-apple-darwin ;;
  Darwin-x86_64)              T=x86_64-apple-darwin ;;
  *) die "No build for $(uname -s) $(uname -m) yet. Build from source: https://github.com/$REPO#build-from-source" ;;
esac

if command -v curl >/dev/null 2>&1; then get() { curl -fsSL "$1" -o "$2"; }
elif command -v wget >/dev/null 2>&1; then get() { wget -qO "$2" "$1"; }
else die "Needs curl or wget."; fi

URL="${APIFERRY_URL:-https://github.com/$REPO/releases/latest/download}"   # override only for testing
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

say "Downloading apiferry-server for $T"
get "$URL/apiferry-server-$T" "$TMP/apiferry-server" || die "Download failed. Is there a published release? https://github.com/$REPO/releases"

get "$URL/SHA256SUMS" "$TMP/SHA256SUMS" 2>/dev/null || die "Couldn't download SHA256SUMS to check the file. Nothing was installed."
{
  want=$(grep " apiferry-server-$T\$" "$TMP/SHA256SUMS" | cut -d' ' -f1)
  if command -v sha256sum >/dev/null 2>&1; then have=$(sha256sum "$TMP/apiferry-server" | cut -d' ' -f1)
  else have=$(shasum -a 256 "$TMP/apiferry-server" | cut -d' ' -f1); fi
  [ -n "$want" ] && [ "$want" = "$have" ] || die "Checksum mismatch: the download is damaged or was changed. Nothing was installed."
  say "Checksum OK"
}
chmod 755 "$TMP/apiferry-server"
VER=$("$TMP/apiferry-server" --version 2>/dev/null) || die "The downloaded server can't run on this system ($(uname -s) $(uname -m)). A 32-bit OS on a 64-bit CPU? Build from source: https://github.com/$REPO#build-from-source"

mkdir -p "$DIR"
# copy then rename: replaces a running server's file safely
cp "$TMP/apiferry-server" "$DIR/.apiferry-server.new" && mv -f "$DIR/.apiferry-server.new" "$DIR/apiferry-server"
say "Installed $DIR/apiferry-server ($VER)"

case ":$PATH:" in *":$DIR:"*) ;; *) say "Add it to your PATH:  export PATH=\"$DIR:\$PATH\"" ;; esac

if [ "$SERVICE" = 1 ]; then
  [ "$(uname -s)" = Linux ] && command -v systemctl >/dev/null 2>&1 || die "--service needs Linux with systemd."
  mkdir -p "$HOME/.config/systemd/user"
  cat > "$HOME/.config/systemd/user/apiferry.service" <<EOF
[Unit]
Description=Apiferry server
After=network-online.target

[Service]
ExecStart="$DIR/apiferry-server" --data "$DATA"
Restart=on-failure

[Install]
WantedBy=default.target
EOF
  systemctl --user daemon-reload
  systemctl --user enable apiferry.service >/dev/null 2>&1
  systemctl --user restart apiferry.service   # also picks up a new version on update
  say "Running as a service. Setup code:  journalctl --user -u apiferry | grep 'Setup code'"
  if [ "$(loginctl show-user "$ME" -p Linger --value 2>/dev/null)" != yes ]; then
    loginctl enable-linger "$ME" 2>/dev/null && say "It will also start at boot, before anyone logs in." \
      || say "Now it starts when you log in. To start at boot even when nobody is logged in:  sudo loginctl enable-linger $ME"
  fi
else
  printf '\n  Start it:   apiferry-server\n'
  printf '  Then open the address it prints and create the admin account (it also prints a setup code).\n'
  printf '  Data is kept in %s\n' "$DATA"
fi
printf '\n  Guide: https://saikatnjm.github.io/apiferry/install.html\n'
