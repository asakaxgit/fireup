#!/usr/bin/env bash
#
# Prove `fireup local`'s Firestore Security Rules work with Google's own
# @firebase/rules-unit-testing: load rules, act as signed-in, signed-out and
# rules-disabled callers, and read the outcomes with assertSucceeds/assertFails.
#
# Builds fireup, starts the local server on a free port (or the port given as
# `$1`), runs tests/local-smoke-rules/smoke.mjs, and tears the server down.
#
# Usage: scripts/smoke-local-rules.sh [port]
#
# Needs Node >= 24.12 (@firebase/rules-unit-testing 6's engines field), and
# network access the first time, to npm-install the library.

set -euo pipefail

# rustup's default install location is not always on a non-login shell's PATH.
export PATH="$HOME/.cargo/bin:$PATH"

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=lib/pick-free-port.sh
source "$repo_root/scripts/lib/pick-free-port.sh"
smoke_dir="$repo_root/tests/local-smoke-rules"
# Honour CARGO_TARGET_DIR so this works from a git worktree, where the default
# target directory is not $repo_root/target.
target_dir="${CARGO_TARGET_DIR:-$repo_root/target}"
port="$(fireup_resolve_port "${1:-}")"
log="$(mktemp -t fireup-local-rules-smoke.XXXXXX.log)"

server_pid=""
cleanup() {
  if [[ -n "$server_pid" ]] && kill -0 "$server_pid" 2>/dev/null; then
    kill "$server_pid" 2>/dev/null || true
    wait "$server_pid" 2>/dev/null || true
  fi
}
trap cleanup EXIT

if [[ ! -d "$smoke_dir/node_modules" ]]; then
  echo "==> installing @firebase/rules-unit-testing"
  (cd "$smoke_dir" && npm install --no-audit --no-fund)
fi

echo "==> building fireup"
cargo build --bin fireup --manifest-path "$repo_root/Cargo.toml"

echo "==> starting fireup local on 127.0.0.1:$port"
"$target_dir/debug/fireup" local --port "$port" >"$log" 2>&1 &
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

echo "==> running the rules-unit-testing smoke test"
# Bounded: a web SDK write that reaches the streaming `Write` RPC is retried
# forever, so a regression there shows up as a hang, not a red check. The suite
# takes seconds.
if FIRESTORE_EMULATOR_HOST="127.0.0.1:$port" timeout 120 node "$smoke_dir/smoke.mjs"; then
  status=0
else
  status=$?
  if [[ "$status" -eq 124 ]]; then
    echo "the rules smoke test did not finish within 120s — the client is hung, \
not slow; check whether a write went to the streaming Write RPC" >&2
  fi
  echo "--- fireup local log ---" >&2
  cat "$log" >&2
fi

rm -f "$log"
exit "$status"
