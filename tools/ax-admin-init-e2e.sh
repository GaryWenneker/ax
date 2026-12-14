#!/usr/bin/env bash
# Start and initialize ax from AX Admin, end to end.
#
#   tools/ax-admin-init-e2e.sh AX_BINARY AX_ADMIN_BINARY [--serve]
#
# Starts ax-admin against an empty configuration with a throwaway HOME, and
# makes two scratch folders: one to initialize from the browser, one that stays
# uninitialized. Runs e2e/init.spec.ts: ax init and `ax mcp remote init` from the
# Initialize blade, Start and connect, the refusal on an existing project, and
# the "ax isn't running · Start ax" banner. Never uses --force.
#
# Ports: AX_E2E_INIT_ADMIN_PORT (ax-admin, default 7320) and AX_E2E_INIT_PORT
# (the initialized project, default 7321). Nothing outside the temp directory
# is touched.
set -euo pipefail

AX_BIN="$(cd "$(dirname "${1:?path to the ax binary}")" && pwd)/$(basename "$1")"
ADMIN_BIN="$(cd "$(dirname "${2:?path to the ax-admin binary}")" && pwd)/$(basename "$2")"
MODE="${3:-test}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ADMIN_PORT="${AX_E2E_INIT_ADMIN_PORT:-7320}"
AX_PORT="${AX_E2E_INIT_PORT:-7321}"
for port in "$ADMIN_PORT" "$AX_PORT"; do
  if lsof -nP -iTCP:"$port" -sTCP:LISTEN >/dev/null 2>&1; then
    echo "port $port is in use; choose another with AX_E2E_INIT_ADMIN_PORT / AX_E2E_INIT_PORT" >&2
    exit 1
  fi
done

WORK="$(mktemp -d "${TMPDIR:-/tmp}/ax-init-e2e.XXXXXX")"
WORK="$(cd "$WORK" && pwd -P)"
PIDS=()
cleanup() {
  # Whatever ax-admin started for the project runs in its own process group.
  lsof -tiTCP:"$AX_PORT" -sTCP:LISTEN 2>/dev/null | while read -r pid; do
    ps -o command= -p "$pid" | grep -q "$WORK" && kill "$pid" 2>/dev/null || true
  done
  for pid in "${PIDS[@]:-}"; do [[ -n "$pid" ]] && kill "$pid" 2>/dev/null || true; done
  wait 2>/dev/null || true
  # A stopped ax can still be flushing its files for a moment.
  for _ in 1 2 3 4 5; do rm -rf "$WORK" 2>/dev/null && break; sleep 1; done
  rm -rf "$WORK" || true
}
trap cleanup EXIT

export HOME="$WORK/home"
# Claude Code's override of ~/.claude would lead `ax statusline install` back to the real one.
unset CLAUDE_CONFIG_DIR
export AX_USAGE_DB="$WORK/home/usage.db"
export AX_TELEMETRY=0
export GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME="Ax e2e" GIT_AUTHOR_EMAIL="ax-e2e@example.invalid" GIT_COMMITTER_NAME="Ax e2e" GIT_COMMITTER_EMAIL="ax-e2e@example.invalid"
unset AX_MCP_TOOLS
mkdir -p "$HOME"

for name in fresh bare; do
  mkdir -p "$WORK/$name"
  printf 'pub fn init_fixture() -> u32 { 1 }\n' > "$WORK/$name/lib.rs"
  git -C "$WORK/$name" init -q -b main
done

mkdir -p "$WORK/admin"
AX_ADMIN_HOME="$WORK/admin" AX_ADMIN_SECRET_STORE=memory AX_ADMIN_AX_BINARY="$AX_BIN" \
  AX_ADMIN_ENVIRONMENTS_FILE="$WORK/admin/environments.json" AX_STACK_DIR="$WORK/stack" \
  AX_REMOTE_RUNTIME_DIR="$WORK/home/.ax/remote-mcp/runtime" \
  "$ADMIN_BIN" --port "$ADMIN_PORT" --no-open > "$WORK/admin.log" 2>&1 &
PIDS+=($!)
for _ in $(seq 1 100); do curl -fs "http://127.0.0.1:$ADMIN_PORT/" >/dev/null 2>&1 && break; sleep 0.2; done

export AX_ADMIN_URL="http://127.0.0.1:$ADMIN_PORT"
export AX_E2E_INIT_FOLDER="$WORK/fresh"
export AX_E2E_INIT_BARE="$WORK/bare"
export AX_E2E_INIT_PORT="$AX_PORT"
if [[ "$MODE" == "--serve" ]]; then
  echo "ax-admin: $AX_ADMIN_URL"
  echo "folders:  $WORK/fresh (to initialize), $WORK/bare (stays uninitialized)"
  echo "Ctrl+C stops it."
  wait
else
  cd "$ROOT/crates/ax-admin/web-ui"
  npx playwright test e2e/init.spec.ts ${AX_E2E_PLAYWRIGHT_ARGS:-}
fi
