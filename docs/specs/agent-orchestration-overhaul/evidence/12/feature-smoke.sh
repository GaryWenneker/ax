#!/usr/bin/env bash
# SPEC-12 V8 (AOO-12-09): smoke test of a headless ax built WITHOUT the
# `orchestration` feature:
#
#   cargo build -p ax-cli --no-default-features \
#     --features "minimal-grammars mimalloc replication" --target-dir target-dev
#   docs/specs/agent-orchestration-overhaul/evidence/12/feature-smoke.sh target-dev/debug/ax
#
# Checks: `ax version` ends "(headless)"; `ax --help` names no orchestration
# command; `ax agent list` (and the other orchestration commands) fail as
# unknown commands; the remote MCP server lists no `ax_orchestration` in
# `tools/list` for an admin key, and `/health` still answers.
#
# Everything runs in a temporary directory with its own HOME.
set -uo pipefail

AX="$(cd "$(dirname "${1:?path to the ax binary}")" && pwd)/$(basename "$1")"
[[ -x "$AX" ]] || { echo "not an executable: $AX" >&2; exit 2; }

WORK="$(mktemp -d "${TMPDIR:-/tmp}/ax-feature-smoke.XXXXXX")"
PID=
cleanup() { [[ -n "$PID" ]] && kill "$PID" 2>/dev/null; wait 2>/dev/null; rm -rf "$WORK"; }
trap cleanup EXIT
export HOME="$WORK/home" AX_HOME_DIR="$WORK/home" AX_USAGE_DB="$WORK/home/usage.db" \
  AX_GLOBAL_DB="$WORK/home/global.db" AX_TELEMETRY=0 AX_NO_UPDATE_CHECK=1 AX_NO_WATCHDOG=1 \
  AX_NO_IDE_PANEL=1 NO_COLOR=1
unset AX_MCP_TOOLS
mkdir -p "$HOME"

failures=0
pass() { echo "ok:   $*"; }
fail() { echo "FAIL: $*"; failures=$((failures + 1)); }

# 1. version
# The first line names the build; a second line may carry the commit stamp.
version="$("$AX" version 2>&1 | head -n 1)"
if [[ "$version" == *"(headless)" ]]; then pass "ax version: $version"; else fail "ax version: $version"; fi

# 2. --help names no orchestration command
help="$("$AX" --help 2>&1)"
found=()
for command in schedule event workflow audit run vendor worker; do
  grep -Eq "^  $command( |$)" <<<"$help" && found+=("$command")
done
if [[ ${#found[@]} -eq 0 ]]; then pass "ax --help names no orchestration command"
else fail "ax --help names orchestration commands: ${found[*]}"; fi

# 3. the orchestration commands are unknown
for args in "agent list" "agent create x.yaml" "schedule list" "run list" "worker list" "workflow list" "event list" "vendor list" "audit"; do
  # shellcheck disable=SC2086
  out="$(cd "$WORK" && "$AX" $args </dev/null 2>&1)"; code=$?
  if [[ $code -ne 0 ]] && grep -Eqi "unrecognized subcommand|unexpected argument" <<<"$out"; then
    pass "ax $args: unknown command (exit $code)"
  else
    fail "ax $args: exit $code: $(head -3 <<<"$out" | tr '\n' ' ')"
  fi
done
# The non-orchestration part of `ax agent` stays.
if "$AX" agent --help 2>&1 | grep -q "economics"; then pass "ax agent economics is still there"
else fail "ax agent --help has no economics"; fi

# 4. remote MCP: tools/list has no ax_orchestration
mkdir -p "$WORK/alpha"
printf 'pub fn smoke() -> u32 { 1 }\n' > "$WORK/alpha/lib.rs"
(cd "$WORK/alpha" && "$AX" init . </dev/null >"$WORK/init.log" 2>&1 && "$AX" index . </dev/null >>"$WORK/init.log" 2>&1) || { fail "ax init"; cat "$WORK/init.log"; }
KEY="smoke-admin-$(cat /proc/sys/kernel/random/uuid 2>/dev/null || date +%s%N)"
SHA="$(printf '%s' "$KEY" | sha256sum | cut -d' ' -f1)"
cat > "$WORK/remote.json" <<JSON
{
  "public_url": "https://ax.example.test",
  "oauth": {"built_in": true, "issuer": "https://ax.example.test/oauth", "jwks_uri": "https://ax.example.test/oauth/jwks"},
  "projects": [{"id": "alpha", "root": "$WORK/alpha", "subjects": ["owner"]}],
  "api_keys": [{"id": "admin", "sha256": "$SHA", "projects": ["alpha"], "write": true, "admin": true}]
}
JSON
"$AX" mcp remote serve --config "$WORK/remote.json" --port 0 >"$WORK/remote.log" 2>&1 &
PID=$!
BASE=
for _ in $(seq 1 150); do
  BASE="$(grep -Eo 'http://127\.0\.0\.1:[0-9]+' "$WORK/remote.log" | head -1)"
  [[ -n "$BASE" ]] && break
  sleep 0.2
done
if [[ -z "$BASE" ]]; then
  fail "remote serve did not start"; cat "$WORK/remote.log"
else
  URL="$BASE/projects/alpha/mcp"
  hdr=(-H "Authorization: Bearer $KEY" -H "Content-Type: application/json" -H "Accept: application/json, text/event-stream")
  curl -s -D "$WORK/init.h" -o "$WORK/init.json" "${hdr[@]}" "$URL" \
    -d '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"smoke","version":"1"}}}'
  SESSION="$(grep -i '^mcp-session-id:' "$WORK/init.h" | cut -d' ' -f2 | tr -d '\r')"
  hdr+=(-H "MCP-Protocol-Version: 2025-06-18")
  curl -s -o "$WORK/tools.json" "${hdr[@]}" ${SESSION:+-H "Mcp-Session-Id: $SESSION"} "$URL" \
    -d '{"jsonrpc":"2.0","id":2,"method":"tools/list"}'
  names="$(grep -Eo '"name": ?"ax_[a-z_]+"' "$WORK/tools.json" | sed -E 's/.*"(ax_[a-z_]+)"/\1/' | sort -u)"
  count="$(wc -l <<<"$names" | tr -d ' ')"
  if [[ -z "$names" ]]; then
    fail "tools/list returned no tools: $(head -c 400 "$WORK/tools.json")"
  elif grep -qx "ax_orchestration" <<<"$names"; then
    fail "tools/list ($count tools, admin key) has ax_orchestration"
  elif ! grep -qx "ax_settings" <<<"$names"; then
    fail "tools/list ($count tools) is not the admin list (no ax_settings)"
  else
    pass "tools/list ($count tools, admin key) has no ax_orchestration"
  fi
  # ax_settings reports the module as not built in, with no orchestration.* setting.
  curl -s -o "$WORK/settings.json" "${hdr[@]}" ${SESSION:+-H "Mcp-Session-Id: $SESSION"} "$URL" \
    -d '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"ax_settings","arguments":{"action":"get"}}}'
  if grep -q '"builtIn":false' "$WORK/settings.json" && ! grep -q '"key":"orchestration\.' "$WORK/settings.json"; then
    pass "ax_settings: orchestration builtIn false, no orchestration.* setting"
  else
    fail "ax_settings: $(grep -Eo '"modules":\{[^}]*\}' "$WORK/settings.json" | head -1)"
  fi
  health="$(curl -s "$BASE/health")"
  if grep -q '"ready":true' <<<"$health"; then pass "/health: $health"; else fail "/health: $health"; fi
fi

echo
if [[ $failures -eq 0 ]]; then echo "feature smoke: all passed"; else echo "feature smoke: $failures failed"; fi
exit $(( failures > 0 ))
