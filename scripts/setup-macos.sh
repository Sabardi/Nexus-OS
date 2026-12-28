#!/bin/sh
# One-run setup for NEXUS OS from source on macOS (Intel or Apple silicon).
# Installs Xcode Command Line Tools (C compiler for SQLite), Homebrew if missing,
# Rust (rustup), Node.js 22+, builds the dashboard and the program, then starts NEXUS.
# Usage:  sh scripts/setup-macos.sh            (install, build and start)
#         sh scripts/setup-macos.sh --no-start (install and build only)
# Port: 7871 by default, so an installed NEXUS on 7870 is not disturbed.
set -eu

PORT="${NEXUS_PORT:-7871}"
START=1
[ "${1:-}" = "--no-start" ] && START=0

cd "$(dirname "$0")/.."
REPO="$(pwd)"

step() { printf '\n==> %s\n' "$1"; }

# 1. Xcode Command Line Tools
step "Checking Xcode Command Line Tools"
if ! xcode-select -p >/dev/null 2>&1; then
    echo "A window will open to install the Command Line Tools. Finish it, then run this script again."
    xcode-select --install || true
    exit 1
fi

# 2. Homebrew (used for Node.js)
step "Checking Homebrew"
if ! command -v brew >/dev/null 2>&1; then
    NONINTERACTIVE=1 /bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"
fi
if [ -x /opt/homebrew/bin/brew ]; then eval "$(/opt/homebrew/bin/brew shellenv)"; fi
if [ -x /usr/local/bin/brew ]; then eval "$(/usr/local/bin/brew shellenv)"; fi

# 3. Node.js 22+
step "Checking Node.js"
NODE_OK=0
if command -v node >/dev/null 2>&1; then
    MAJOR="$(node -p 'process.versions.node.split(".")[0]')"
    [ "$MAJOR" -ge 22 ] && NODE_OK=1
fi
if [ "$NODE_OK" -eq 0 ]; then
    brew install node
fi

# 4. Rust (stable, via rustup)
step "Checking Rust"
if [ -f "$HOME/.cargo/env" ]; then . "$HOME/.cargo/env"; fi
if ! command -v rustup >/dev/null 2>&1; then
    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal -c rustfmt -c clippy
    . "$HOME/.cargo/env"
fi
rustup toolchain install stable --profile minimal -c rustfmt -c clippy
rustup default stable

# 5. Dashboard (embedded into the program)
step "Installing and building the dashboard"
(cd apps/dashboard && npm ci && npm run build)

# 6. The program
step "Building NEXUS (release)"
cargo build --release --locked -p nexus-cli
EXE="$REPO/target/release/nexus"
[ -x "$EXE" ] || { echo "Build finished but $EXE is missing."; exit 1; }
echo "Built: $EXE"

if [ "$START" -eq 0 ]; then
    echo "Done. Start later with the command below."
    exit 0
fi

# 7. Start with a separate data folder. The port is set in config.toml there (created once).
step "Starting NEXUS on port $PORT"
DATA="$REPO/data"
mkdir -p "$DATA"
if [ ! -f "$DATA/config.toml" ]; then
    printf '[server]\nhost = "127.0.0.1"\nport = %s\n' "$PORT" > "$DATA/config.toml"
fi
echo "Data folder: $DATA"
echo "Dashboard:   http://127.0.0.1:$PORT  (the setup link with the one-time code is printed below)"
echo "Keep this window open. Ctrl+C stops NEXUS."
exec "$EXE" --data-dir "$DATA" serve --no-open
