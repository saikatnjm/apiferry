#!/bin/sh
# Try Apiferry on your own PC with a demo API: starts both and prints the links. Ctrl+C stops both.
# Data goes to a throwaway folder, so a real install (if any) is never touched.
#   sh scripts/try-locally.sh       # uses target/release/apiferry-server, or apiferry-server on your PATH
# Change the ports or folder with PORT=..., API_PORT=..., DATA=...
set -e
cd "$(dirname "$0")/.."
PORT=${PORT:-8793}; API_PORT=${API_PORT:-4010}; DATA=${DATA:-${TMPDIR:-/tmp}/apiferry-try}
BIN=target/release/apiferry-server
[ -x "$BIN" ] || BIN=$(command -v apiferry-server || true)
[ -n "$BIN" ] || { echo "No apiferry-server found. Install it (docs/install.md) or build it: cargo build --release -p apiferry-server"; exit 1; }
command -v python3 >/dev/null 2>&1 || { echo "The demo API needs Python 3. Install it and run this again."; exit 1; }
mkdir -p "$DATA"
python3 scripts/demo-api.py "$API_PORT" & API=$!
nice -n 10 "$BIN" --port "$PORT" --host 127.0.0.1 --data "$DATA" >"$DATA/server.log" 2>&1 & SRV=$!
trap 'kill $API $SRV 2>/dev/null' INT TERM EXIT
# wait until the server answers (up to 10 s)
i=0
until (command -v curl >/dev/null 2>&1 && curl -fs "http://127.0.0.1:$PORT/api/info" >/dev/null 2>&1) || [ $i -ge 20 ]; do
  kill -0 $SRV 2>/dev/null || { echo "The server stopped. Its log:"; cat "$DATA/server.log"; exit 1; }
  i=$((i + 1)); sleep 0.5
done
cat <<MSG

  Apiferry:  http://127.0.0.1:$PORT      (create the first account: it becomes the admin, no code needed)
  Demo API:  http://127.0.0.1:$API_PORT  (sign in as demo / demo123)

  In Apiferry: Import -> pick examples/demo-collection.json, then examples/demo-environment.json.
  Select the "Demo API (local)" environment, run "Auth / Sign in", then anything else.

  Ctrl+C stops both.

MSG
wait
