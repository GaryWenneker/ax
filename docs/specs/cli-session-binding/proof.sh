#!/usr/bin/env bash
# Usage: proof.sh <ax-binary> <empty-or-scratch-workdir>
# Runs the CLI-only agent loop (no MCP, no --session) in a throwaway copy of
# test-smoke with its own HOME and usage.db, then prints what ax recorded.
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
AX="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"; W="${2:?workdir}"
case "$W" in /|"$HOME") echo "refusing workdir $W"; exit 2;; esac
rm -rf "$W"; mkdir -p "$W/home"; W="$(cd "$W" && pwd)"
cp -r "$(git -C "$HERE" rev-parse --show-toplevel)/test-smoke" "$W/proj"
export HOME="$W/home" AX_HOME_DIR="$W/home" AX_USAGE_DB="$W/home/.ax/usage.db"
export AX_TELEMETRY=0 AX_NO_UPDATE_CHECK=1 AX_AGENT=claude
unset AX_SESSION CLAUDECODE
cd "$W/proj"
git init -q . 2>/dev/null; git add -A >/dev/null; git -c user.email=t@t -c user.name=t commit -qm init >/dev/null
echo "== ax init/index"; "$AX" init >/dev/null 2>&1; "$AX" index >/dev/null 2>&1; echo "index exit=$?"
echo "== 1) ax preflight (no --session, like an agent following CLAUDE.md)"
"$AX" preflight --prompt "How does the smoke app start?" 2>/dev/null | grep -o '<ax_chat session=[^ >]*' | head -1
echo "== 2) ax explore"; "$AX" explore "main entry" >/dev/null 2>&1; echo "exit=$?"
echo "== 3) ax query";   "$AX" query main >/dev/null 2>&1; echo "exit=$?"
echo "== 4) second ax preflight (next turn)"
"$AX" preflight --prompt "Now add a flag" 2>/dev/null | grep -o '<ax_chat session=[^ >]*' | head -1
echo "== 5) ax turn begin / finish without ids"
printf 'Fix the start flag' | "$AX" turn begin --prompt-stdin 2>&1 | tail -1
"$AX" explore "start flag" >/dev/null 2>&1
printf '{"outcome":"done"}' | "$AX" turn finish --outcome-stdin 2>&1 | tail -1
echo
echo "######## EVIDENCE ########"
DB="$W/home/.ax/usage.db"
echo "-- current CLI session file"; { cat .ax/cli-session.json 2>/dev/null && echo; } || echo "(none)"
python3 "$HERE/evidence.py" "$DB" "$W/proj"; exit 0
sqlite3 -header "$DB" "SELECT session_id,status,source,agent,title FROM ax_session" 2>&1
echo "-- registered turns"
sqlite3 -header "$DB" "SELECT session_id,turn_id,source,state FROM ax_session_turn" 2>&1 || sqlite3 "$DB" ".tables"
echo "-- call log (mcp_calls): tool, transport, session_id"
sqlite3 -header "$DB" "SELECT tool,transport,ok,session_id FROM mcp_calls ORDER BY id" 2>&1
echo "-- session events (mcp_session_index)"
sqlite3 -header "$DB" "SELECT session_id,tool,count(*) n FROM mcp_session_index GROUP BY 1,2" 2>&1
echo "-- activity events with a session"
sqlite3 -header "$DB" "SELECT operation,session_id,turn_id FROM activity_events ORDER BY rowid" 2>&1 | head -30
echo "-- verbose log lines stamped with session="
LOG=$(ls -1 .ax/logs/*.log .ax/*.log 2>/dev/null | head -5); echo "files: $LOG"
cat $LOG 2>/dev/null | grep -c "session=" ; cat $LOG 2>/dev/null | grep "inbound tool" | head -4
