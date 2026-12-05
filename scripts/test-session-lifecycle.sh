#!/usr/bin/env bash
# End-to-end check of the session registry through the CLI only (no MCP server).
# Covers the 15 acceptance scenarios of docs/specs/session-lifecycle/SPEC.md.
# Usage: test-session-lifecycle.sh [path-to-ax]   (default: ax on PATH)
# Every project is a temporary folder and the usage store is a temporary file
# (AX_USAGE_DB), so nothing of the machine's own projects or ~/.ax/usage.db is touched.
# Needs jq and sqlite3.
set -euo pipefail

AX="${1:-$(command -v ax)}"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/ax-session-lifecycle.XXXXXX")"
trap 'rm -rf "$WORK"' EXIT
export AX_USAGE_DB="$WORK/usage.db"
export AX_TELEMETRY=off
export RUST_LOG=error

PASS=0
FAIL=0
ok() { PASS=$((PASS + 1)); printf 'ok   %s\n' "$1"; }
bad() { FAIL=$((FAIL + 1)); printf 'FAIL %s\n' "$1"; }
check() { if [[ "$2" == "$3" ]]; then ok "$1"; else bad "$1 (expected '$3', got '$2')"; fi; }

project() {
  local dir="$WORK/$1"
  mkdir -p "$dir"
  printf 'pub fn %s() {}\n' "$1" > "$dir/lib.rs"
  (cd "$dir" && git init -q && git add . && git -c user.email=t@t -c user.name=t commit -qm init)
  (cd "$dir" && "$AX" init . </dev/null >/dev/null 2>&1)
  printf '%s' "$dir"
}
in_project() { local dir="$1"; shift; (cd "$dir" && "$AX" "$@"); }

A="$(project alpha)"
B="$(project beta)"

# 1. A session without an objective.
S="$(in_project "$A" session start --agent e2e --json | jq -r .session)"
[[ "$S" == axs_* ]] && ok "1 session start returns an id" || bad "1 session start returns an id ($S)"

# 2. Immediately listed and readable.
check "2 list shows the new session" "$(in_project "$A" sessions list --json | jq -r --arg s "$S" '[.sessions[] | select(.id == $s)] | length')" 1
check "2 get finds the new session" "$(in_project "$A" sessions get "$S" --json | jq -r .session.id)" "$S"
check "2 the new session is active" "$(in_project "$A" sessions get "$S" --json | jq -r .session.status)" active

# 3. A turn without working context.
T="$(printf 'Investigate the login redirect' | in_project "$A" turn begin --session "$S" --prompt-stdin --json | jq -r .turnId)"
RECEIPT="$(printf 'Found it' | in_project "$A" turn finish --session "$S" --turn "$T" --outcome-stdin --json)"
check "3 turn finishes" "$(jq -r .state <<<"$RECEIPT")" finished

# 4. Exactly one turn.
GET="$(in_project "$A" sessions get "$S" --json)"
check "4 one turn" "$(jq -r .session.turnCount <<<"$GET")" 1
check "4 turns come from the registry" "$(jq -r .session.turnSource <<<"$GET")" registry

# 5. The turn's memory id.
MEM="$(jq -r .memory_id <<<"$RECEIPT")"
check "5 the turn names its memory" "$(jq -r '.turns[0].memoryId' <<<"$GET")" "$MEM"

# 6. End the session; twice changes nothing.
in_project "$A" session end --session "$S" >/dev/null
in_project "$A" session end --session "$S" >/dev/null
check "6 ended session is completed" "$(in_project "$A" sessions get "$S" --json | jq -r .session.status)" completed

# 7. Still listed, turn still there.
check "7 completed session is listed" "$(in_project "$A" sessions list --status completed --json | jq -r --arg s "$S" '[.sessions[] | select(.id == $s)] | length')" 1
check "7 its turn stays" "$(in_project "$A" sessions get "$S" --json | jq -r .session.turnCount)" 1

# 8. A new process reads the same (the CLI holds no state between runs).
for run in 1 2; do
  check "8 run $run: get after restart" "$(in_project "$A" sessions get "$S" --json | jq -r '.session.status + "/" + (.session.turnCount|tostring) + "/" + .turns[0].memoryId')" "completed/1/$MEM"
done

# 9. A historical session that only older records know: drop its registry rows.
H="$(in_project "$A" session start --json | jq -r .session)"
HT="$(printf 'Old work' | in_project "$A" turn begin --session "$H" --prompt-stdin --json | jq -r .turnId)"
printf 'Done' | in_project "$A" turn finish --session "$H" --turn "$HT" --outcome-stdin --json >/dev/null
sqlite3 "$AX_USAGE_DB" "DELETE FROM ax_session_turn WHERE session_id='$H'; DELETE FROM ax_session WHERE session_id='$H';"
DOCTOR="$(in_project "$A" sessions doctor --json)"
check "9 doctor finds the unregistered session" "$(jq -r --arg s "$H" '[.findings[] | select(.sessionId == $s and .kind == "unregistered-session")] | length' <<<"$DOCTOR")" 1
check "9 dry run writes nothing" "$(in_project "$A" sessions repair --dry-run --json >/dev/null; sqlite3 "$AX_USAGE_DB" "SELECT COUNT(*) FROM ax_session WHERE session_id='$H'")" 0
in_project "$A" sessions repair --json >/dev/null
check "9 repair registers it" "$(in_project "$A" sessions get "$H" --json | jq -r '.session.origin + "/" + (.session.turnCount|tostring)')" "recovered/1"
ls "$WORK/backups" 2>/dev/null | grep -q '^sessions-' && ok "9 repair wrote a backup" || bad "9 repair wrote a backup"

# 10. A second repair adds nothing.
SECOND="$(in_project "$A" sessions repair --json)"
check "10 second repair applies nothing" "$(jq -r .applied <<<"$SECOND")" 0
check "10 no duplicate turns" "$(sqlite3 "$AX_USAGE_DB" "SELECT COUNT(*) FROM ax_session_turn WHERE session_id='$H'")" 1

# 11. Interrupted persistence: the snapshot says finished, the registry still says open.
I="$(in_project "$A" session start --json | jq -r .session)"
IT="$(printf 'Crash test' | in_project "$A" turn begin --session "$I" --prompt-stdin --json | jq -r .turnId)"
printf 'Done' | in_project "$A" turn finish --session "$I" --turn "$IT" --outcome-stdin --json >/dev/null
sqlite3 "$AX_USAGE_DB" "UPDATE ax_session_turn SET state='open', ended_at_ms=NULL, memory_id=NULL WHERE session_id='$I'"
check "11 doctor sees the lost update" "$(in_project "$A" sessions doctor --json | jq -r --arg s "$I" '[.findings[] | select(.sessionId == $s and .kind == "turn-state-mismatch")] | length')" 1
in_project "$A" sessions repair >/dev/null
check "11 repair restores the turn" "$(in_project "$A" sessions get "$I" --json | jq -r '.turns[0].state')" finished

# 12. All of the above ran through the CLI without an MCP server.
check "12 no MCP server was needed" "$(in_project "$A" sessions list --source cli --json | jq -r '[.sessions[] | select(.registered)] | length >= 3')" true

# 13. list and get agree.
LIST_ROW="$(in_project "$A" sessions list --json | jq -c --arg s "$S" '.sessions[] | select(.id == $s) | [.status, .turns, .source]')"
GET_ROW="$(in_project "$A" sessions get "$S" --json | jq -c '[.session.status, .session.turnCount, .session.source]')"
check "13 list and get agree" "$LIST_ROW" "$GET_ROW"

# 14. Concurrent turns in one session, and two projects kept apart.
C="$(in_project "$A" session start --json | jq -r .session)"
for n in 1 2 3 4 5 6; do
  (printf 'Parallel %s' "$n" | in_project "$A" turn begin --session "$C" --prompt-stdin --json >/dev/null) &
done
wait
check "14 six concurrent turns, numbered 1..6" "$(sqlite3 "$AX_USAGE_DB" "SELECT group_concat(seq) FROM (SELECT seq FROM ax_session_turn WHERE session_id='$C' ORDER BY seq)")" "1,2,3,4,5,6"
OTHER="$(in_project "$B" session start --json | jq -r .session)"
check "14 project A does not list B's session" "$(in_project "$A" sessions list --json | jq -r --arg s "$OTHER" '[.sessions[] | select(.id == $s)] | length')" 0
check "14 project B does not list A's session" "$(in_project "$B" sessions list --json | jq -r --arg s "$S" '[.sessions[] | select(.id == $s)] | length')" 0

# 15. Replay in a new chat: another agent finds the session, its turns and memory, and resumes it.
REPLAY="$(in_project "$A" sessions list --agent e2e --json | jq -r '.sessions[0].id')"
check "15 a new chat finds the session by agent" "$REPLAY" "$S"
check "15 the replay has the turn and memory" "$(in_project "$A" sessions get "$REPLAY" --json | jq -r '.turns[0].memoryId')" "$MEM"
in_project "$A" session resume --session "$REPLAY" >/dev/null
check "15 resume makes it active" "$(in_project "$A" sessions get "$REPLAY" --json | jq -r .session.status)" active

printf '\n%d passed, %d failed\n' "$PASS" "$FAIL"
[[ "$FAIL" -eq 0 ]]
