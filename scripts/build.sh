#!/bin/sh
# Build the dashboard and the nexus program. Changes nothing outside this folder.
set -eu
cd "$(dirname "$0")/.."
(cd apps/dashboard && npm ci && npm run build)
cargo build --release --locked
echo "Done: target/release/nexus"
