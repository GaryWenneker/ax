#!/usr/bin/env bash
# Real run of the Usage page change in a sandbox: a throwaway project, its own
# HOME and usage database, seeded with a month of model use that is 1204% of a
# 180 euro budget, a call log with large and failed answers, and read-guard
# advice. Nothing outside the temp directory is touched.
#
#   bash docs/specs/usage-budget-reset-advice-cost/real-run.sh AX_BINARY            # CLI and tool checks, then exit
#   bash docs/specs/usage-budget-reset-advice-cost/real-run.sh AX_BINARY AX_ADMIN_BINARY --serve [PORT]
#
# With --serve it starts `ax mcp remote serve` and ax-admin, prints the
# address and a throwaway admin key, and keeps both running until Ctrl+C.
set -euo pipefail

AX_BIN="$(cd "$(dirname "${1:?path to the ax binary}")" && pwd)/$(basename "$1")"
ADMIN_BIN="${2:-}"
MODE="${3:-check}"
ADMIN_PORT="${4:-7098}"

WORK="$(mktemp -d "${TMPDIR:-/tmp}/ax-usage-run.XXXXXX")"
WORK="$(cd "$WORK" && pwd -P)"
PIDS=()
cleanup() {
  for pid in "${PIDS[@]:-}"; do [[ -n "$pid" ]] && kill "$pid" 2>/dev/null || true; done
  wait 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT

export HOME="$WORK/home"
export AX_USAGE_DB="$WORK/home/usage.db"
export AX_TELEMETRY=0
unset AX_MCP_TOOLS
mkdir -p "$HOME/.ax" "$WORK/demo"
P="$WORK/demo"

cat > "$HOME/.ax/pricing.toml" <<TOML
[models.demo-large]
input_per_mtok = 10.0
output_per_mtok = 50.0
cache_read_per_mtok = 1.0
cache_write_per_mtok = 12.5

[models.demo-small]
input_per_mtok = 1.0
output_per_mtok = 5.0
cache_read_per_mtok = 0.1
cache_write_per_mtok = 1.25
TOML

printf 'pub fn remote_fixture() -> u32 { 1 }\n' > "$P/lib.rs"
# An indexed source file of 8,000 bytes: 200 functions of 40 bytes each.
for n in $(seq 100 299); do printf 'pub fn value_%s() -> u32 { %s + 100 }\n' "$n" "$n"; done > "$P/big.rs"
[[ "$(wc -c < "$P/big.rs" | tr -d ' ')" == 8000 ]] || { echo "big.rs is not 8000 bytes" >&2; exit 1; }
(cd "$P" && "$AX_BIN" init . </dev/null >/dev/null 2>&1 && "$AX_BIN" index . </dev/null >/dev/null 2>&1)
[[ -f "$P/.ax/ax.db" ]] || { echo "ax init failed" >&2; exit 1; }
(cd "$P" && "$AX_BIN" budget set --project --monthly 180 --currency eur --usd-per-eur 1.08 --working-days 22 >/dev/null)
# `ax costs` reads the budget of ~/.ax/config.json (here the sandbox home), the remote tool the project's.
(cd "$P" && "$AX_BIN" budget set --monthly 180 --currency eur --usd-per-eur 1.08 --working-days 22 >/dev/null)

# The usage database gets its schema from the first command that opens it.
(cd "$P" && "$AX_BIN" costs month >/dev/null 2>&1) || true
[[ -f "$AX_USAGE_DB" ]] || { echo "the usage database was not created" >&2; exit 1; }

NOW_MS=$(($(date +%s) * 1000))
MONTH_START_MS=$(($(date -j -f "%Y-%m-%d %H:%M:%S" "$(date +%Y-%m)-01 00:00:00" +%s) * 1000))
EARLIER_MS=$(( (MONTH_START_MS + NOW_MS) / 2 ))
# Spend this month, all before now: 2,000.00 + 340.56 = 2,340.56 USD, which is
# 1204% of 180 EUR at 1.08 (194.40 USD).
sqlite3 "$AX_USAGE_DB" <<SQL
INSERT INTO agent_usage_event (agent, session_id, turn_id, project, provider, model, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, confidence, created_at) VALUES
 ('claude', 's1', 't1', '$P', 'demo', 'demo-large', 100000000, 20000000, 0, 0, 'estimated', $EARLIER_MS),
 ('claude', 's1', 't2', '$P', 'demo', 'demo-small', 140560000, 40000000, 0, 0, 'estimated', $((EARLIER_MS + 1000))),
 ('cursor', 's2', 't1', '$P', 'demo', 'unpriced-model', 5000, 100, NULL, NULL, 'estimated', $((EARLIER_MS + 2000)));
INSERT INTO mcp_call_log (tool, project, response_chars, response_tokens_est, ok, created_at, savings_eligible, counterfactual_tokens_est, tokens_saved_est, counterfactual_files) VALUES
 ('ax_explore', '$P', 20000, 5000, 1, $((NOW_MS - 3600000)), 1, 30000, 25000, 6),
 ('ax_explore', '$P', 10000, 2500, 1, $((NOW_MS - 3500000)), 1, 9000, 6500, 2),
 ('ax_explore', '$P', 3200, 800, 1, $((NOW_MS - 3400000)), 1, 4000, 3200, 1),
 ('ax_node', '$P', 160, 40, 0, $((NOW_MS - 3300000)), 0, NULL, NULL, NULL),
 ('ax_node', '$P', 160, 40, 0, $((NOW_MS - 3200000)), 0, NULL, NULL, NULL),
 ('ax_node', '$P', 160, 40, 0, $((NOW_MS - 3100000)), 0, NULL, NULL, NULL),
 ('ax_node', '$P', 4000, 1000, 1, $((NOW_MS - 3000000)), 1, 6000, 5000, 1);
SQL

# Read-guard advice through the real hook: one read of an indexed file, one search for a known symbol.
export AX_READ_GUARD_STATE="$WORK/read-guard.json"
guard() { (cd "$P" && printf '%s' "$1" | "$AX_BIN" read-guard --ide claude >/dev/null 2>&1) || true; }
guard "{\"session_id\":\"conv-1\",\"cwd\":\"$P\",\"tool_name\":\"Read\",\"tool_input\":{\"file_path\":\"$P/big.rs\"}}"
guard "{\"session_id\":\"conv-2\",\"cwd\":\"$P\",\"tool_name\":\"Grep\",\"tool_input\":{\"pattern\":\"remote_fixture\"}}"

show() { printf '\n--- %s ---\n' "$1"; }
show "ax costs month, before the reset (budget lines)"
(cd "$P" && "$AX_BIN" costs month 2>/dev/null | grep -E "^(Budget|Spent|Remaining|Projected|Not counted|Known events|Unknown events)")
show "ax agent optimize"
(cd "$P" && "$AX_BIN" agent optimize)

if [[ "$MODE" != "--serve" ]]; then
  show "ax budget reset (global) and --project"
  (cd "$P" && "$AX_BIN" budget reset && "$AX_BIN" budget reset --project)
  grep -c "resetAt" "$HOME/.ax/config.json" "$P/ax.json"
  show "ax costs month, after the reset"
  (cd "$P" && "$AX_BIN" costs month 2>/dev/null | grep -E "^(Budget|Spent|Remaining|Projected|Not counted|Known events|Unknown events)")
  show "ax budget reset --undo (global) and --project --undo"
  (cd "$P" && "$AX_BIN" budget reset --undo && "$AX_BIN" budget reset --project --undo)
  if grep -q "resetAt" "$P/ax.json" "$HOME/.ax/config.json"; then echo "resetAt is still stored" >&2; exit 1; fi
  show "ax costs month, after the undo"
  (cd "$P" && "$AX_BIN" costs month 2>/dev/null | grep -E "^(Budget|Spent|Remaining|Projected|Not counted)")
  exit 0
fi

[[ -x "$ADMIN_BIN" ]] || { echo "ax-admin binary not found" >&2; exit 1; }
ADMIN_BIN="$(cd "$(dirname "$ADMIN_BIN")" && pwd)/$(basename "$ADMIN_BIN")"
ADMIN_KEY="run-admin-$(uuidgen | tr 'A-Z' 'a-z')"
sha() { printf '%s' "$1" | shasum -a 256 | cut -d' ' -f1; }
cat > "$WORK/remote-mcp.json" <<JSON
{
  "public_url": "https://ax.example.test",
  "oauth": {"built_in": true, "issuer": "https://ax.example.test/oauth", "jwks_uri": "https://ax.example.test/oauth/jwks"},
  "projects": [{"id": "demo", "root": "$P", "subjects": ["owner"]}],
  "api_keys": [{"id": "admin", "sha256": "$(sha "$ADMIN_KEY")", "projects": ["demo"], "write": true, "admin": true}]
}
JSON
wait_for() { # file pattern
  for _ in $(seq 1 150); do
    grep -Eo "$2" "$1" 2>/dev/null | head -1 && return 0
    sleep 0.2
  done
  echo "timed out waiting for $2 in $1:" >&2; cat "$1" >&2; return 1
}
"$AX_BIN" mcp remote serve --config "$WORK/remote-mcp.json" --port 0 > "$WORK/remote.log" 2>&1 &
PIDS+=($!)
REMOTE="$(wait_for "$WORK/remote.log" 'http://127\.0\.0\.1:[0-9]+')"
AX_ADMIN_HOME="$WORK/admin-home" AX_ADMIN_SECRET_STORE=memory \
  "$ADMIN_BIN" --port "$ADMIN_PORT" --no-open > "$WORK/admin.log" 2>&1 &
PIDS+=($!)
ADMIN="$(wait_for "$WORK/admin.log" 'http://127\.0\.0\.1:[0-9]+')"
cat <<INFO

ax-admin: $ADMIN
address:  $REMOTE/projects/demo/mcp
key file: $WORK/admin.key
project:  $P
Ctrl+C stops both servers and deletes $WORK
INFO
printf '%s' "$ADMIN_KEY" > "$WORK/admin.key"
wait
