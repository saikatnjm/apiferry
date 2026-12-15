#!/bin/sh
# Apiferry desktop app installer for Linux and macOS. No root needed.
#
#   curl -fsSL https://saikatnjm.github.io/apiferry/app.sh | sh
#
# Downloads the latest release for your OS and CPU from GitHub, checks its SHA-256 against the
# release's SHA256SUMS, then installs:
#   Linux: ~/.local/bin/apiferry, plus a menu entry and icon (change the folder with APIFERRY_DIR=/some/dir)
#   macOS: /Applications/Apiferry.app (or ~/Applications when /Applications isn't writable)
# Run it again to update. To remove it: sh install.sh --uninstall
set -eu

REPO="saikatnjm/apiferry"
URL="${APIFERRY_URL:-https://github.com/$REPO/releases/latest/download}"   # or an older release: .../releases/download/v0.2.11
UNINSTALL=0
for a in "$@"; do [ "$a" = "--uninstall" ] && UNINSTALL=1; done

say() { printf '\033[36m>\033[0m %s\n' "$*"; }
die() { printf '\033[31mx %s\033[0m\n' "$*" >&2; exit 1; }

OS=$(uname -s)
case "$OS-$(uname -m)" in
  Linux-x86_64|Linux-amd64)  ASSET=Apiferry-linux-x86_64.tar.gz ;;
  Darwin-arm64)              ASSET=Apiferry-macos-aarch64.app.tar.gz ;;
  Darwin-x86_64)             ASSET=Apiferry-macos-x64.app.tar.gz ;;
  Linux-*) die "No desktop build for Linux on $(uname -m) yet. Build it from source: https://github.com/$REPO/blob/main/CONTRIBUTING.md" ;;
  *) die "No desktop build for $(uname -s) $(uname -m). On Windows use: irm https://saikatnjm.github.io/apiferry/app.ps1 | iex" ;;
esac

# Linux places (XDG); macOS uses one .app folder.
BIN_DIR="${APIFERRY_DIR:-$HOME/.local/bin}"
case "$BIN_DIR" in /*) ;; *) BIN_DIR="$PWD/$BIN_DIR" ;; esac
SHARE="${XDG_DATA_HOME:-$HOME/.local/share}"
DESKTOP_FILE="$SHARE/applications/apiferry.desktop"
ICON_FILE="$SHARE/icons/hicolor/256x256/apps/apiferry.png"
if [ -w /Applications ]; then APPS=/Applications; else APPS="$HOME/Applications"; fi

if [ "$UNINSTALL" = 1 ]; then
  if [ "$OS" = Darwin ]; then
    rm -rf "/Applications/Apiferry.app" "$HOME/Applications/Apiferry.app"
  else
    rm -f "$BIN_DIR/apiferry" "$DESKTOP_FILE" "$ICON_FILE"
  fi
  say "Apiferry removed. Your saved data was kept."
  exit 0
fi

if command -v curl >/dev/null 2>&1; then get() { curl -fsSL "$1" -o "$2"; }
elif command -v wget >/dev/null 2>&1; then get() { wget -qO "$2" "$1"; }
else die "Needs curl or wget."; fi

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

say "Downloading $ASSET"
get "$URL/$ASSET" "$TMP/$ASSET" || die "Download failed. Check your internet connection. Releases: https://github.com/$REPO/releases"

# Never install a file we couldn't check.
get "$URL/SHA256SUMS" "$TMP/SHA256SUMS" 2>/dev/null || die "Couldn't download SHA256SUMS to check the file. Nothing was installed."
want=$(grep " \*\{0,1\}$ASSET\$" "$TMP/SHA256SUMS" | cut -d' ' -f1)
if command -v sha256sum >/dev/null 2>&1; then have=$(sha256sum "$TMP/$ASSET" | cut -d' ' -f1)
else have=$(shasum -a 256 "$TMP/$ASSET" | cut -d' ' -f1); fi
[ -n "$want" ] && [ "$want" = "$have" ] || die "Checksum mismatch: the download is damaged or was changed. Nothing was installed."
say "Checksum OK"

mkdir -p "$TMP/x"
tar -xzf "$TMP/$ASSET" -C "$TMP/x" || die "The download couldn't be unpacked."

if [ "$OS" = Darwin ]; then
  [ -d "$TMP/x/Apiferry.app" ] || die "The download has no Apiferry.app inside."
  mkdir -p "$APPS"
  rm -rf "$APPS/Apiferry.app.new"
  cp -R "$TMP/x/Apiferry.app" "$APPS/Apiferry.app.new"
  rm -rf "$APPS/Apiferry.app"
  mv "$APPS/Apiferry.app.new" "$APPS/Apiferry.app"
  say "Installed $APPS/Apiferry.app"
  printf '\n  Open it from Launchpad or Spotlight ("Apiferry"), or run:  open "%s/Apiferry.app"\n' "$APPS"
else
  [ -f "$TMP/x/apiferry" ] || die "The download has no apiferry program inside."
  chmod 755 "$TMP/x/apiferry"
  VER=$("$TMP/x/apiferry" --version 2>/dev/null) || die "The downloaded app can't run on this system. Build it from source: https://github.com/$REPO/blob/main/CONTRIBUTING.md"
  mkdir -p "$BIN_DIR" "$(dirname "$DESKTOP_FILE")" "$(dirname "$ICON_FILE")"
  # copy then rename: safe even while the app is open
  cp "$TMP/x/apiferry" "$BIN_DIR/.apiferry.new" || { rm -f "$BIN_DIR/.apiferry.new"; die "Couldn't write to $BIN_DIR (disk full, or no permission?). Nothing was changed."; }
  mv -f "$BIN_DIR/.apiferry.new" "$BIN_DIR/apiferry" || die "Couldn't replace $BIN_DIR/apiferry."
  if [ -f "$TMP/x/apiferry.png" ]; then cp "$TMP/x/apiferry.png" "$ICON_FILE" || true; fi
  cat > "$DESKTOP_FILE" <<EOF
[Desktop Entry]
Type=Application
Name=Apiferry
Comment=API client for you and your team
Exec="$BIN_DIR/apiferry" %F
Icon=apiferry
Terminal=false
Categories=Development;
StartupWMClass=apiferry
EOF
  command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$(dirname "$DESKTOP_FILE")" >/dev/null 2>&1 || true
  say "Installed $BIN_DIR/apiferry ($VER)"
  case ":$PATH:" in *":$BIN_DIR:"*) ;; *) say "To start it from a terminal, add it to your PATH:  export PATH=\"$BIN_DIR:\$PATH\"" ;; esac
  printf '\n  Open "Apiferry" from your app menu, or run:  apiferry\n'
fi
printf '  Work alone with "This computer", or type your team server'"'"'s address.\n'
