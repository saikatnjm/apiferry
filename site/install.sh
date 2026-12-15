#!/bin/sh
# Apiferry team server installer for Linux and macOS. No root needed.
#
#   curl -fsSL https://saikatnjm.github.io/apiferry/install.sh | sh
#
# Downloads the latest release for your OS and CPU from GitHub, checks its SHA-256 against the
# release's SHA256SUMS, installs it, and on Linux with systemd starts it as a service that comes
# back after a reboot. Then it prints the address to open and the one-time setup code.
#
#   As a normal user: ~/.local/bin/apiferry-server, user service "apiferry", data in ~/.local/share/apiferry
#   As root:          /usr/local/bin/apiferry-server, system service "apiferry", data in /var/lib/apiferry
#   macOS, or Linux without systemd: installs the program; start it with  apiferry-server
#
# Options (after  sh -s -- ):
#   --no-service   only install the program, don't start anything
#   --port N       listen on port N instead of 8080
#   --uninstall    stop and remove the service and the program (your data is kept)
# Run it again to update: the service restarts with the new version, your data stays.
set -eu

REPO="saikatnjm/apiferry"
URL="${APIFERRY_URL:-https://github.com/$REPO/releases/latest/download}"   # or an older release: .../releases/download/v0.2.11
GUIDE="https://saikatnjm.github.io/apiferry/install.html"
OS=$(uname -s)
ROOT=0; [ "$(id -u)" = 0 ] && ROOT=1
SERVICE=1; UNINSTALL=0; PORT=8080
while [ $# -gt 0 ]; do
  case "$1" in
    --no-service) SERVICE=0 ;;
    --service) SERVICE=1 ;;   # the default now; still accepted
    --uninstall) UNINSTALL=1 ;;
    --port) PORT="${2:-}"; shift ;;
    --port=*) PORT="${1#--port=}" ;;
    *) printf 'Unknown option %s. Options: --no-service, --port N, --uninstall\n' "$1" >&2; exit 2 ;;
  esac
  shift
done
case "$PORT" in ''|*[!0-9]*) printf 'x --port needs a number\n' >&2; exit 2 ;; esac

say() { printf '\033[36m>\033[0m %s\n' "$*"; }
die() { printf '\033[31mx %s\033[0m\n' "$*" >&2; exit 1; }

# Where things go
if [ "$ROOT" = 1 ]; then DEF_DIR=/usr/local/bin; else DEF_DIR="$HOME/.local/bin"; fi
DIR="${APIFERRY_DIR:-$DEF_DIR}"
case "$DIR" in /*) ;; *) DIR="$PWD/$DIR" ;; esac
if [ "$ROOT" = 1 ] && [ "$OS" = Linux ]; then DATA=/var/lib/apiferry
elif [ "$OS" = Darwin ]; then DATA="$HOME/Library/Application Support/Apiferry"
else DATA="${XDG_DATA_HOME:-$HOME/.local/share}/apiferry"; fi   # the server's own default folder

# systemd: a system service as root, a user service otherwise
if [ "$ROOT" = 1 ]; then
  SCTL="systemctl"; JCTL="journalctl"; UNIT_DIR=/etc/systemd/system
else
  SCTL="systemctl --user"; JCTL="journalctl --user"; UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
fi
has_systemd() {
  [ "$OS" = Linux ] && command -v systemctl >/dev/null 2>&1 || return 1
  if [ "$ROOT" = 1 ]; then [ -d /run/systemd/system ]; else systemctl --user show-environment >/dev/null 2>&1; fi
}

if [ "$UNINSTALL" = 1 ]; then
  if [ -f "$UNIT_DIR/apiferry.service" ] && has_systemd; then
    $SCTL disable --now apiferry.service >/dev/null 2>&1 || true
    rm -f "$UNIT_DIR/apiferry.service"
    $SCTL daemon-reload || true
    say "Service stopped and removed."
  fi
  rm -f "$DIR/apiferry-server"
  say "Apiferry server removed. Your data was kept in $DATA"
  exit 0
fi

case "$OS-$(uname -m)" in
  # Linux builds are static (musl): any distro, old or new, glibc or Alpine.
  Linux-x86_64|Linux-amd64)   T=x86_64-unknown-linux-musl ;;
  Linux-aarch64|Linux-arm64)  T=aarch64-unknown-linux-musl ;;
  Darwin-arm64)               T=aarch64-apple-darwin ;;
  Darwin-x86_64)              T=x86_64-apple-darwin ;;
  *) die "No build for $OS $(uname -m) yet. Use Docker, or build from source: https://github.com/$REPO/blob/main/docs/install.md" ;;
esac

if command -v curl >/dev/null 2>&1; then get() { curl -fsSL "$1" -o "$2"; }
elif command -v wget >/dev/null 2>&1; then get() { wget -qO "$2" "$1"; }
else die "Needs curl or wget."; fi

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

say "Downloading apiferry-server for $T"
get "$URL/apiferry-server-$T" "$TMP/apiferry-server" || die "Download failed. Check your internet connection, or see https://github.com/$REPO/releases"

# Never install a file we couldn't check.
get "$URL/SHA256SUMS" "$TMP/SHA256SUMS" 2>/dev/null || die "Couldn't download SHA256SUMS to check the file. Nothing was installed."
want=$(grep " \*\{0,1\}apiferry-server-$T\$" "$TMP/SHA256SUMS" | cut -d' ' -f1)
if command -v sha256sum >/dev/null 2>&1; then have=$(sha256sum "$TMP/apiferry-server" | cut -d' ' -f1)
else have=$(shasum -a 256 "$TMP/apiferry-server" | cut -d' ' -f1); fi
[ -n "$want" ] && [ "$want" = "$have" ] || die "Checksum mismatch: the download is damaged or was changed. Nothing was installed."
say "Checksum OK"

chmod 755 "$TMP/apiferry-server"
VER=$("$TMP/apiferry-server" --version 2>/dev/null) || die "The downloaded server can't run on this system ($OS $(uname -m)). A 32-bit OS on a 64-bit CPU? Use Docker or build from source: https://github.com/$REPO/blob/main/docs/install.md"

mkdir -p "$DIR"
# copy then rename: replaces a running server's file safely
cp "$TMP/apiferry-server" "$DIR/.apiferry-server.new" || { rm -f "$DIR/.apiferry-server.new"; die "Couldn't write to $DIR (disk full, or no permission?). Nothing was changed."; }
mv -f "$DIR/.apiferry-server.new" "$DIR/apiferry-server" || die "Couldn't replace $DIR/apiferry-server."
say "Installed $DIR/apiferry-server ($VER)"
ON_PATH=1
case ":$PATH:" in *":$DIR:"*) ;; *) ON_PATH=0 ;; esac
if [ "$ON_PATH" = 1 ]; then CMD=apiferry-server; else CMD="$DIR/apiferry-server"; fi

# This machine's address on the local network, for teammates
lan_ip() {
  ip=""
  if [ "$OS" = Darwin ]; then ip=$(ipconfig getifaddr en0 2>/dev/null || ipconfig getifaddr en1 2>/dev/null || true)
  else
    ip=$(hostname -I 2>/dev/null | awk '{print $1}') || ip=""
    [ -n "$ip" ] || ip=$(ip route get 1.1.1.1 2>/dev/null | awk '{for (i = 1; i < NF; i++) if ($i == "src") { print $(i + 1); exit }}') || ip=""
  fi
  printf '%s' "$ip"
}
LAN=$(lan_ip)
LOCAL_URL="http://localhost:$PORT"
if [ -n "$LAN" ]; then TEAM_URL="http://$LAN:$PORT"; else TEAM_URL="http://<this computer's address>:$PORT"; fi

if [ "$SERVICE" = 1 ] && has_systemd; then
  HAD_DB=0; [ -f "$DATA/apiferry.db" ] && HAD_DB=1
  mkdir -p "$UNIT_DIR"
  if [ "$ROOT" = 1 ]; then
    # DynamicUser: runs as a throwaway system user that can write only its own data folder
    cat > "$UNIT_DIR/apiferry.service" <<EOF
[Unit]
Description=Apiferry server
After=network-online.target
Wants=network-online.target

[Service]
ExecStart="$DIR/apiferry-server" --data /var/lib/apiferry --port $PORT
DynamicUser=yes
StateDirectory=apiferry
Restart=on-failure

[Install]
WantedBy=multi-user.target
EOF
  else
    mkdir -p "$DATA"
    cat > "$UNIT_DIR/apiferry.service" <<EOF
[Unit]
Description=Apiferry server
After=network-online.target

[Service]
ExecStart="$DIR/apiferry-server" --data "$DATA" --port $PORT
Restart=on-failure

[Install]
WantedBy=default.target
EOF
  fi
  $SCTL daemon-reload || die "systemd didn't accept the service. Run again with --no-service and start it by hand."
  $SCTL enable apiferry.service >/dev/null 2>&1 || die "Couldn't turn on the service. Run again with --no-service and start it by hand."
  # restart, not start: also picks up a new version on update
  $SCTL restart apiferry.service || die "The service didn't start. See why:  $JCTL -u apiferry -n 20"

  # Wait for it to come up and write its setup code (a fresh server) or settle (an existing one).
  CODE=""; i=0
  while [ $i -lt 10 ]; do
    if [ -f "$DATA/setup-code.txt" ]; then CODE=$(tr -d ' \r\n' < "$DATA/setup-code.txt"); [ -n "$CODE" ] && break; fi
    [ "$HAD_DB" = 1 ] && [ $i -ge 2 ] && break
    i=$((i + 1)); sleep 1
  done
  if ! $SCTL is-active --quiet apiferry.service; then
    die "The service didn't start. See why:  $JCTL -u apiferry -n 20   (port $PORT in use? Run again with --port 8090)"
  fi

  if [ "$ROOT" = 0 ]; then
    ME="${USER:-$(id -un)}"
    if [ "$(loginctl show-user "$ME" -p Linger --value 2>/dev/null)" != yes ]; then
      loginctl enable-linger "$ME" >/dev/null 2>&1 && LINGER="It also starts at boot, before anyone logs in." \
        || LINGER="It starts when you log in. To start it at boot even when nobody is logged in:  sudo loginctl enable-linger $ME"
    else LINGER="It also starts at boot, before anyone logs in."; fi
  else LINGER="It also starts at boot."; fi

  printf '\n\033[32m  Apiferry server is running on port %s.\033[0m %s\n\n' "$PORT" "$LINGER"
  if [ -n "$CODE" ]; then
    printf '  Next: create the admin account.\n'
    printf '    On this computer, open  %s  (no code needed)\n' "$LOCAL_URL"
    printf '    From another computer, open  %s  and type the setup code:  %s\n' "$TEAM_URL" "$CODE"
  else
    printf '  This server already has its admin account. Sign in at  %s\n' "$LOCAL_URL"
  fi
  printf '\n  Share this address with your team:  %s\n' "$TEAM_URL"
  printf '  Stop / start / logs:  %s stop apiferry  |  %s start apiferry  |  %s -u apiferry\n' "$SCTL" "$SCTL" "$JCTL"
else
  if [ "$SERVICE" = 1 ] && [ "$OS" = Linux ]; then say "No systemd here, so it was not set up as a service."; fi
  [ "$ON_PATH" = 1 ] || say "To run it by name, add the folder to your PATH:  export PATH=\"$DIR:\$PATH\""
  PORT_ARG=""; [ "$PORT" = 8080 ] || PORT_ARG=" --port $PORT"
  # as root on Linux, keep the data where a service would (the server's own default is root's home)
  [ "$ROOT" = 1 ] && [ "$OS" = Linux ] && PORT_ARG=" --data $DATA$PORT_ARG"
  printf '\n  Next: start it:  %s%s\n' "$CMD" "$PORT_ARG"
  printf '  Then open  %s  on this computer and create the admin account (no code needed).\n' "$LOCAL_URL"
  printf '  From another computer, open the "team:" address it prints and type the setup code it prints.\n'
  printf '  Data is kept in %s\n' "$DATA"
fi
printf '  Forgot a password?  "%s/apiferry-server" --reset-password you@example.com --data "%s"\n' "$DIR" "$DATA"
printf '\n  Guide: %s\n' "$GUIDE"
