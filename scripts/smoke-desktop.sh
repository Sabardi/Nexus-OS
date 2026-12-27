#!/bin/sh
# Start the desktop app with an empty data folder, wait until its window has
# loaded the dashboard, and stop it. Usage: smoke-desktop.sh PATH_TO_PROGRAM
set -eu
data=$(mktemp -d)
command -v cygpath >/dev/null && data=$(cygpath -w "$data")
export NEXUS_DATA_DIR="$data" NEXUS_PORT=17870
"$1" &
app=$!
trap 'kill $app 2>/dev/null || true' EXIT
for _ in $(seq 60); do
    if grep -qs "dashboard window ready" "$data/logs/nexus.jsonl"; then
        curl -fsS "http://127.0.0.1:$NEXUS_PORT/api/status"
        echo
        echo "The window has loaded the dashboard."
        exit 0
    fi
    sleep 1
done
echo "The window did not load the dashboard within 60 seconds."
cat "$data/logs/nexus.jsonl" || true
exit 1
