#!/usr/bin/env bash
#
# Prove the optional `fireup-admin` wrapper (packages/fireup-admin) points
# Google's official firebase-admin at `fireup local`: Firestore and Auth calls
# made through an app from `initializeFireupApp()` must reach this server.
#
# Builds fireup, starts the local server on a free port, builds the wrapper,
# runs its end-to-end test, and tears the server down.
#
# Usage: scripts/smoke-local-admin-wrapper.sh [port]
#
# Needs network access the first time, to npm-install firebase-admin and
# TypeScript into packages/fireup-admin.

set -euo pipefail

# rustup's default install location is not always on a non-login shell's PATH.
export PATH="$HOME/.cargo/bin:$PATH"

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=lib/pick-free-port.sh
source "$repo_root/scripts/lib/pick-free-port.sh"
pkg_dir="$repo_root/packages/fireup-admin"
# Honour CARGO_TARGET_DIR, or the binary we build is not the one we start.
target_dir="${CARGO_TARGET_DIR:-$repo_root/target}"
port="$(fireup_resolve_port "${1:-}")"
project_id=fireup-admin-smoke
log="$(mktemp -t fireup-local-admin-wrapper.XXXXXX.log)"

server_pid=""
cleanup() {
  if [[ -n "$server_pid" ]] && kill -0 "$server_pid" 2>/dev/null; then
    kill "$server_pid" 2>/dev/null || true
    wait "$server_pid" 2>/dev/null || true
  fi
}
trap cleanup EXIT

if [[ ! -d "$pkg_dir/node_modules/firebase-admin" ]]; then
  echo "==> installing the wrapper's dependencies"
  (cd "$pkg_dir" && npm ci --no-audit --no-fund)
fi

echo "==> building fireup"
cargo build --bin fireup --manifest-path "$repo_root/Cargo.toml"

# The wrapper must not be handed a host by the environment: it is the thing
# under test. With no emulator variable exported, Firestore can only reach this
# server through the wrapper's endpoint rewrite.
unset FIRESTORE_EMULATOR_HOST FIREBASE_AUTH_EMULATOR_HOST DATASTORE_EMULATOR_HOST

echo "==> starting fireup local on 127.0.0.1:$port"
"$target_dir/debug/fireup" local --port "$port" --project-id "$project_id" >"$log" 2>&1 &
server_pid=$!

# Wait for the port to accept connections rather than sleeping a guess.
for _ in $(seq 1 50); do
  if node -e "
    const net = require('net')
    const s = net.connect($port, '127.0.0.1')
    s.on('connect', () => { s.destroy(); process.exit(0) })
    s.on('error', () => process.exit(1))
  " 2>/dev/null; then
    break
  fi
  fireup_fail_if_server_died "$server_pid" "$log" "$port"
  sleep 0.1
done
fireup_fail_if_server_died "$server_pid" "$log" "$port"

echo "==> running the wrapper's end-to-end test"
# Bounded: a client that hangs should be a red test, not a stalled CI job.
if FIREUP_ADMIN_TEST_HOST="127.0.0.1:$port" FIREUP_ADMIN_TEST_PROJECT_ID="$project_id" \
  timeout 120 npm --prefix "$pkg_dir" run --silent test:local; then
  status=0
else
  status=$?
  if [[ "$status" -eq 124 ]]; then
    echo "the wrapper's end-to-end test did not finish within 120s" >&2
  fi
  echo "--- fireup local log ---" >&2
  cat "$log" >&2
fi

rm -f "$log"
exit "$status"
