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
SERVICE=0
for a in "$@"; do [ "$a" = "--service" ] && SERVICE=1; done

say() { printf '\033[36m›\033[0m %s\n' "$*"; }
die() { printf '\033[31m✗ %s\033[0m\n' "$*" >&2; exit 1; }

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64|Linux-amd64)   T=x86_64-unknown-linux-gnu ;;
  Linux-aarch64|Linux-arm64)  T=aarch64-unknown-linux-gnu ;;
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

if get "$URL/SHA256SUMS" "$TMP/SHA256SUMS" 2>/dev/null; then
  want=$(grep " apiferry-server-$T\$" "$TMP/SHA256SUMS" | cut -d' ' -f1)
  if command -v sha256sum >/dev/null 2>&1; then have=$(sha256sum "$TMP/apiferry-server" | cut -d' ' -f1)
  else have=$(shasum -a 256 "$TMP/apiferry-server" | cut -d' ' -f1); fi
  [ -n "$want" ] && [ "$want" = "$have" ] || die "Checksum mismatch: the download is damaged or was changed. Nothing was installed."
  say "Checksum OK"
fi

mkdir -p "$DIR"
install -m 755 "$TMP/apiferry-server" "$DIR/apiferry-server" 2>/dev/null || { cp "$TMP/apiferry-server" "$DIR/apiferry-server"; chmod 755 "$DIR/apiferry-server"; }
say "Installed $DIR/apiferry-server ($("$DIR/apiferry-server" --version 2>/dev/null || echo ok))"

case ":$PATH:" in *":$DIR:"*) ;; *) say "Add it to your PATH:  export PATH=\"$DIR:\$PATH\"" ;; esac

if [ "$SERVICE" = 1 ]; then
  [ "$(uname -s)" = Linux ] && command -v systemctl >/dev/null 2>&1 || die "--service needs Linux with systemd."
  mkdir -p "$HOME/.config/systemd/user"
  cat > "$HOME/.config/systemd/user/apiferry.service" <<EOF
[Unit]
Description=Apiferry server
After=network-online.target

[Service]
ExecStart=$DIR/apiferry-server --data $HOME/.local/share/apiferry
Restart=on-failure

[Install]
WantedBy=default.target
EOF
  systemctl --user daemon-reload
  systemctl --user enable --now apiferry.service
  say "Started as a service. Logs and the setup code:  journalctl --user -u apiferry | grep 'Setup code'"
  say "To keep it running after you log out:  sudo loginctl enable-linger $USER"
else
  printf '\n  Start it:   apiferry-server\n'
  printf '  Then open the address it prints and create the admin account (it also prints a setup code).\n'
fi
printf '\n  Guide: https://saikatnjm.github.io/apiferry/install.html\n'
