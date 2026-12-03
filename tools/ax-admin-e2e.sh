#!/usr/bin/env bash
# Real run of ax-admin against a real headless Ax, driven by a browser.
#
#   tools/ax-admin-e2e.sh AX_BINARY AX_ADMIN_BINARY [--serve]
#
# Creates two throwaway projects in a temp directory, serves them with
# `ax mcp remote serve`, starts ax-admin against an empty configuration and runs
# the Playwright story in crates/ax-admin/web-ui/e2e. With --serve it prints the
# addresses and keys and keeps both servers running until Ctrl+C.
#
# This sandbox starts empty and is for the automated browser story. Its
# ax-admin always runs on the same port, 7099 (AX_E2E_ADMIN_PORT to change it);
# a busy port stops the run instead of picking another one. Manual testing uses
# your own ax-admin with its saved connections, on port 58784:
#   target-dev/release/ax-admin --port 58784 --no-open
#
# Nothing outside the temp directory is touched: HOME, the Ax usage database
# and the ax-admin configuration all point into it, and keys stay in memory.
set -euo pipefail

AX_BIN="$(cd "$(dirname "${1:?path to the ax binary}")" && pwd)/$(basename "$1")"
ADMIN_BIN="$(cd "$(dirname "${2:?path to the ax-admin binary}")" && pwd)/$(basename "$2")"
MODE="${3:-test}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ADMIN_PORT="${AX_E2E_ADMIN_PORT:-7099}"
[[ -x "$AX_BIN" && -x "$ADMIN_BIN" ]] || { echo "binaries not found" >&2; exit 1; }
# A random id; Linux without uuidgen (minimal containers) reads the kernel's.
new_id() {
  if command -v uuidgen >/dev/null 2>&1; then uuidgen | tr 'A-Z' 'a-z'
  else cat /proc/sys/kernel/random/uuid; fi
}
if lsof -nP -iTCP:"$ADMIN_PORT" -sTCP:LISTEN >/dev/null 2>&1; then
  echo "port $ADMIN_PORT is in use (a test ax-admin still running?); stop it first:" >&2
  lsof -nP -iTCP:"$ADMIN_PORT" -sTCP:LISTEN >&2
  exit 1
fi

WORK="$(mktemp -d "${TMPDIR:-/tmp}/ax-admin-e2e.XXXXXX")"
WORK="$(cd "$WORK" && pwd -P)"
PIDS=()
cleanup() {
  for pid in "${PIDS[@]:-}"; do [[ -n "$pid" ]] && kill "$pid" 2>/dev/null || true; done
  wait 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT

export HOME="$WORK/home"
# The wiki publish step commits with git; the sandbox home has no git identity.
export GIT_AUTHOR_NAME="Ax e2e" GIT_AUTHOR_EMAIL="ax-e2e@example.invalid" GIT_COMMITTER_NAME="Ax e2e" GIT_COMMITTER_EMAIL="ax-e2e@example.invalid"
export AX_USAGE_DB="$WORK/home/usage.db"
export AX_TELEMETRY=0
unset AX_MCP_TOOLS
mkdir -p "$HOME"

CONTEXT_KEY="e2e-context-$(new_id)"
ADMIN_KEY="e2e-admin-$(new_id)"
BETA_KEY="e2e-beta-$(new_id)"
sha() { printf '%s' "$1" | shasum -a 256 | cut -d' ' -f1; }

for project in alpha beta; do
  mkdir -p "$WORK/$project"
  printf 'pub fn remote_fixture() -> u32 { 1 }\n' > "$WORK/$project/lib.rs"
  # No terminal input: from an interactive shell `ax init` would wait, unseen, on its agent installer.
  (cd "$WORK/$project" && "$AX_BIN" init . </dev/null >/dev/null 2>&1 && "$AX_BIN" index . </dev/null >/dev/null 2>&1)
  [[ -f "$WORK/$project/.ax/ax.db" ]] || { echo "ax init failed for $project" >&2; exit 1; }
done

# Specs for the nested plans story (docs/specs/admin-nested-plans/SPEC.md): "Billing" with
# two plans, the second with two revisions, and "Search" without a plan.
seed_spec() { # command json
  (cd "$WORK/alpha" && "$AX_BIN" "$1" "$2" </dev/null) | grep -q '"ok":true' || { echo "seeding with ax $1 failed" >&2; exit 1; }
}
seed_spec spec-create '{"projectId":"alpha","specId":"billing","specTitle":"Billing","specBody":"# Billing\n\nCharge the recorded amount.","planId":"ledger","planTitle":"Ledger","planBody":"# Ledger\n\nRecord the ledger.","sessionId":"e2e","turnId":"seed-1"}'
seed_spec spec-plan '{"projectId":"alpha","specId":"billing","planId":"ledger-alt","planTitle":"Other ledger","planBody":"# Other ledger\n\nRecord it another way.","sessionId":"e2e","turnId":"seed-2"}'
seed_spec spec-revise '{"planId":"ledger-alt","basedOn":1,"body":"# Other ledger\n\nRecord it another way, then check the total.","sessionId":"e2e","turnId":"seed-3"}'
seed_spec spec-import '{"projectId":"alpha","specId":"search","specTitle":"Search","specBody":"# Search\n\nFind the recorded amount.","sessionId":"e2e","turnId":"seed-4"}'

cat > "$WORK/remote-mcp.json" <<JSON
{
  "public_url": "https://ax.example.test",
  "oauth": {"built_in": true, "issuer": "https://ax.example.test/oauth", "jwks_uri": "https://ax.example.test/oauth/jwks"},
  "projects": [
    {"id": "alpha", "root": "$WORK/alpha", "subjects": ["owner"]},
    {"id": "beta", "root": "$WORK/beta", "subjects": ["owner"]}
  ],
  "api_keys": [
    {"id": "context", "sha256": "$(sha "$CONTEXT_KEY")", "projects": ["alpha"]},
    {"id": "admin", "sha256": "$(sha "$ADMIN_KEY")", "projects": ["alpha"], "write": true, "admin": true},
    {"id": "beta", "sha256": "$(sha "$BETA_KEY")", "projects": ["beta"]}
  ]
}
JSON

wait_for() { # file pattern
  for _ in $(seq 1 150); do
    grep -Eo "$2" "$1" 2>/dev/null | head -1 && return 0
    sleep 0.2
  done
  echo "timed out waiting for $2 in $1:" >&2; cat "$1" >&2; return 1
}

# Replication (a build with the `replication` feature): its credentials come from the environment, so
# the story never touches the credential store of this computer.
REPLICATION_TOKEN="e2e-replication-$(new_id)"
REPLICATION_CONTROL="e2e-control-$(new_id)"
REPLICATION=0
# The `ax server` commands exist when the build has replication: the headless
# build by default, and not one built without that feature.
"$AX_BIN" server --help >/dev/null 2>&1 && REPLICATION=1
AX_COMMAND_CENTER_REPLICATION_TOKEN="$REPLICATION_TOKEN" AX_COMMAND_CENTER_NODE_CONTROL="$REPLICATION_CONTROL" \
  "$AX_BIN" mcp remote serve --config "$WORK/remote-mcp.json" --port 0 > "$WORK/remote.log" 2>&1 &
PIDS+=($!)
REMOTE="$(wait_for "$WORK/remote.log" 'http://127\.0\.0\.1:[0-9]+')"

AX_ADMIN_HOME="$WORK/admin-home" AX_ADMIN_SECRET_STORE=memory \
  "$ADMIN_BIN" --port "$ADMIN_PORT" --no-open > "$WORK/admin.log" 2>&1 &
PIDS+=($!)
ADMIN="$(wait_for "$WORK/admin.log" 'http://127\.0\.0\.1:[0-9]+')"

export AX_ADMIN_URL="$ADMIN"
export AX_E2E_ALPHA_URL="$REMOTE/projects/alpha/mcp"
export AX_E2E_BETA_URL="$REMOTE/projects/beta/mcp"
export AX_E2E_ALPHA_DIR="$WORK/alpha"
# The headless ax itself, for stories that seed a project through its CLI.
export AX_E2E_AX_BIN="$AX_BIN"
# For the leak checks of the API keys story: a new key must reach none of these.
export AX_E2E_REMOTE_CONFIG="$WORK/remote-mcp.json" AX_E2E_REMOTE_LOG="$WORK/remote.log" AX_E2E_ADMIN_LOG="$WORK/admin.log"
export AX_E2E_REPLICATION="$REPLICATION" AX_E2E_REPLICATION_TOKEN="$REPLICATION_TOKEN" AX_E2E_REPLICATION_CONTROL="$REPLICATION_CONTROL"
export AX_E2E_CONTEXT_KEY="$CONTEXT_KEY" AX_E2E_ADMIN_KEY="$ADMIN_KEY" AX_E2E_BETA_KEY="$BETA_KEY"

if [[ "$MODE" == "--serve" ]]; then
  cat <<INFO
ax-admin:        $ADMIN
alpha (context): $AX_E2E_ALPHA_URL   key: $CONTEXT_KEY
alpha (admin):   $AX_E2E_ALPHA_URL   key: $ADMIN_KEY
beta (context):  $AX_E2E_BETA_URL   key: $BETA_KEY
Ctrl+C stops both servers and deletes $WORK
INFO
  wait
  exit 0
fi

# AX_E2E_PLAYWRIGHT_ARGS passes extra arguments, for example --grep-invert "access:" while a step is unfinished.
# shellcheck disable=SC2086
(cd "$ROOT/crates/ax-admin/web-ui" && eval "npx playwright test ${AX_E2E_PLAYWRIGHT_ARGS:-}")

# A9: keys never reach the configuration file or either process log.
for secret in "$CONTEXT_KEY" "$ADMIN_KEY" "$BETA_KEY"; do
  if grep -rF -- "$secret" "$WORK/admin-home" "$WORK/admin.log" 2>/dev/null; then
    echo "FAIL: a key was written by ax-admin" >&2; exit 1
  fi
done
echo "e2e ok: no key in ax-admin's files or log"
