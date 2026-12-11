#!/bin/sh
# Try Apiferry on your own PC with a demo API: starts both, prints the links. Ctrl+C stops both.
# Data goes to a throwaway folder, so your real install (if any) is never touched.
#   sh scripts/try-locally.sh            # uses target/release/apiferry-server, or `apiferry-server` on PATH
set -e
cd "$(dirname "$0")/.."
PORT=${PORT:-8793}; API_PORT=${API_PORT:-4010}; DATA=${DATA:-/tmp/apiferry-try}
BIN=target/release/apiferry-server
[ -x "$BIN" ] || BIN=$(command -v apiferry-server || true)
[ -n "$BIN" ] || { echo "No apiferry-server found. Build it: cargo build --release -p apiferry-server"; exit 1; }
mkdir -p "$DATA"
python3 scripts/demo-api.py "$API_PORT" & API=$!
nice -n 10 "$BIN" --port "$PORT" --host 127.0.0.1 --data "$DATA" & SRV=$!
trap 'kill $API $SRV 2>/dev/null' INT TERM EXIT
sleep 1
cat <<MSG

  Apiferry:  http://127.0.0.1:$PORT      (create the first account; it becomes the admin)
  Demo API:  http://127.0.0.1:$API_PORT  (sign in as demo / demo123)

  In Apiferry: Import -> pick examples/demo-collection.json and examples/demo-environment.json,
  select the "Demo API (local)" environment, run "Auth / Sign in", then anything else.

MSG
wait
