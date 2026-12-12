#!/usr/bin/env bash
# End to end: ax fills the topic notes (.ax/memory/) by itself after a turn,
# for every agent, each line with its source. Runs on a scratch project with
# its own HOME and usage database; never reads or writes a real .ax.
#   tools/topic-notes-e2e.sh [AX_BINARY]   (default: ax on PATH)
set -uo pipefail
AX="${1:-$(command -v ax)}"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/ax-topic-notes-e2e.XXXXXX")"; WORK="$(cd "$WORK" && pwd -P)"
trap 'rm -rf "$WORK"' EXIT
export HOME="$WORK/home" AX_HOME_DIR="$WORK/home" AX_USAGE_DB="$WORK/home/usage.db" \
  AX_GLOBAL_DB="$WORK/home/global.db" AX_TELEMETRY=0 AX_NO_UPDATE_CHECK=1 AX_NO_WATCHDOG=1 \
  AX_NO_IDE_PANEL=1 AX_INTEL_MODEL_SUMMARY=0 NO_COLOR=1
unset AX_MCP_TOOLS AX_SESSION
mkdir -p "$HOME"
P="$WORK/project"; mkdir -p "$P"; printf 'pub fn f() -> u32 { 1 }\n' > "$P/lib.rs"
(cd "$P" && git init -q && "$AX" init . </dev/null >/dev/null 2>&1) || { echo "FAIL ax init"; exit 1; }
PASS=0; FAIL=0
check() { if [[ "$2" == ok ]]; then echo "PASS $1"; PASS=$((PASS+1)); else echo "FAIL $1: $2"; FAIL=$((FAIL+1)); fi; }
notes() { cat "$P"/.ax/memory/*.md 2>/dev/null | grep -v '^#' ; }
ms() { python3 -c 'import time; print(int(time.time()*1000))'; }
hook() { # phase json
  (cd "$P" && printf '%s' "$2" | "$AX" turn-hook "$1" >/dev/null 2>&1)
}

# 1. Claude Code (session_id, hook_event_name)
hook start "{\"session_id\":\"e2e-claude\",\"cwd\":\"$P\",\"hook_event_name\":\"UserPromptSubmit\",\"prompt\":\"From now on always store money as integer cents, never as floats.\"}"
t0=$(ms); hook end "{\"session_id\":\"e2e-claude\",\"cwd\":\"$P\",\"hook_event_name\":\"Stop\",\"last_assistant_message\":\"Done.\"}"; t1=$(ms)
END_MS=$((t1-t0))
notes | grep -q 'integer cents.*(source: session e2e-claude turn ' && check "claude: directive in a note with session+turn" ok \
  || check "claude: directive in a note with session+turn" "$(notes | head -5)"

# 2. GitHub Copilot (camelCase sessionId, no event)
hook start "{\"sessionId\":\"e2e-copilot\",\"cwd\":\"$P\",\"prompt\":\"You must always run the database migrations before the seed script.\"}"
hook end "{\"sessionId\":\"e2e-copilot\",\"cwd\":\"$P\"}"
notes | grep -q 'database migrations.*(source: session e2e-copilot turn ' && check "copilot: directive in a note with session+turn" ok \
  || check "copilot: directive in a note with session+turn" "$(notes | head -5)"

# 3. Chit-chat adds nothing
before="$(notes | wc -l)"
hook start "{\"session_id\":\"e2e-chat\",\"cwd\":\"$P\",\"hook_event_name\":\"UserPromptSubmit\",\"prompt\":\"Thanks, looks great! How was your weekend?\"}"
hook end "{\"session_id\":\"e2e-chat\",\"cwd\":\"$P\",\"hook_event_name\":\"Stop\",\"last_assistant_message\":\"Fine.\"}"
[[ "$(notes | wc -l)" == "$before" ]] && check "chit-chat: no note line" ok || check "chit-chat: no note line" "$(notes | tail -2)"

# 4. The same decision again from another agent is not repeated
hook start "{\"sessionId\":\"e2e-copilot-2\",\"cwd\":\"$P\",\"prompt\":\"From now on always store money as integer cents, never as floats.\"}"
hook end "{\"sessionId\":\"e2e-copilot-2\",\"cwd\":\"$P\"}"
[[ "$(notes | grep -c 'integer cents')" == 1 ]] && check "dedupe across agents" ok || check "dedupe across agents" "$(notes | grep 'integer cents')"

# 5. An approved captured rule is promoted with its rule id; a manual run is idempotent
(cd "$P" && "$AX" policy capture --yes "Never commit generated protobuf files to git." . </dev/null >/dev/null 2>&1)
(cd "$P" && "$AX" intel promote --path "$P" </dev/null >/dev/null 2>&1)
notes | grep -q 'protobuf.*(source: rule ' && check "approved rule promoted with rule id" ok || check "approved rule promoted with rule id" "$(notes | tail -3)"
again="$(cd "$P" && "$AX" intel promote --path "$P" --json </dev/null 2>/dev/null | python3 -c 'import json,sys; print(len(json.load(sys.stdin)["added"]))')"
[[ "$again" == 0 ]] && check "second promote adds nothing" ok || check "second promote adds nothing" "added=$again"

# 6. A CLI / MCP turn (Codex, the local model, scripts): ax turn begin/finish promotes in the background
(cd "$P" && echo "Voortaan altijd de changelog bijwerken bij elke release." | "$AX" turn begin --session e2e-codex --agent codex --prompt-stdin --json >/dev/null 2>&1 \
  && "$AX" turn finish --session e2e-codex --json >/dev/null 2>&1)
for _ in 1 2 3 4 5 6 7 8 9 10; do notes | grep -q changelog && break; sleep 0.5; done
notes | grep -q 'changelog.*(source: session e2e-codex turn ' && check "cli turn (codex): directive in a note" ok || check "cli turn (codex): directive in a note" "$(notes | tail -2)"

# 7. Every auto line carries a source; MEMORY.md lists every note
nosrc="$(grep -h '^- [0-9]\{4\}-' "$P"/.ax/memory/*.md | grep -vc '(source: ')"
[[ "$nosrc" == 0 ]] && check "every dated line has a source" ok || check "every dated line has a source" "$nosrc without"
missing=0; for f in "$P"/.ax/memory/*.md; do b="$(basename "$f" .md)"; [[ "$b" == MEMORY ]] && continue; grep -q "$b" "$P/.ax/memory/MEMORY.md" || missing=1; done
[[ "$missing" == 0 ]] && check "MEMORY.md index lists every note" ok || check "MEMORY.md index lists every note" "$(cat "$P/.ax/memory/MEMORY.md")"

echo "--- notes"; for f in "$P"/.ax/memory/*.md; do echo "## $(basename "$f")"; cat "$f"; done
echo "--- turn-hook end (with promotion): ${END_MS} ms"
echo "RESULT pass=$PASS fail=$FAIL"
[[ "$FAIL" == 0 ]]
