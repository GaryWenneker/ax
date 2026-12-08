#!/usr/bin/env bash
# SPEC-12 V2 / AOO-12-02: the orchestration lifecycle of the slim build, from a
# fresh install to recovery after a crash, with a stand-in `claude` (no paid
# call is ever made). Linux x86_64.
#
#   bash docs/specs/agent-orchestration-overhaul/evidence/12/lifecycle.sh \
#        --ax <path to a slim ax> [--stand-in <file>] [--log <path>] [--keep]
#
# Steps (each prints one PASS or FAIL line; the table comes at the end):
#    1 fresh-install   ax init in a new Git project
#    2 upgrade         a project store and machine settings as 2026.3.0 left
#                      them (the schema fixture of
#                      crates/ax-orchestrator/tests/fixtures/orch_schema_2026_3_0.sql
#                      and rows in the shape of crates/ax-mcp/tests/upgrade_2026_3_0.rs)
#                      are opened by this build: the module stays off, then
#                      every row is kept once it is switched on
#    3 migration       ax agent migrate --dry-run names the stored agent, the
#                      migration moves it, a second dry run changes nothing
#    4 default-off     a fresh machine has the module off: an orchestration
#                      write (ax event emit) is refused, no orch_ table appears,
#                      and a running `ax mcp remote serve` holds no lease
#    5 activation      ax settings set orchestration.enabled=true (the guide's command)
#    6 auto-start      the service inside `ax mcp remote serve` takes the lease
#                      without `ax schedule serve`; a due `once` schedule fires
#                      and its run completes
#    7 deactivation    ax settings set orchestration.enabled=false: the service
#                      stops and the lease is released while the server runs
#    8 shutdown        SIGTERM to the server: clean exit, lease released
#    9 recovery        kill -9 during a run; a new server takes the lease
#                      again, the run ends unknown_outcome (started, outcome
#                      not known; never run again), its process tree is stopped
#
# Nothing is edited by hand: every setting goes through `ax settings set`, every
# agent and schedule through `ax agent create` / `ax schedule create`. The only
# files written directly are the 2026.3.0 fixture (step 2) and the remote
# server's configuration (an input file, as an operator writes it).
#
# Isolation: a new temporary folder with its own HOME and AX_HOME_DIR. Every
# AX_* variable of the caller is unset. No other project or ax state is read.
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO="$(cd "$HERE/../../../../.." && pwd)"
FIXTURE="$REPO/crates/ax-orchestrator/tests/fixtures/orch_schema_2026_3_0.sql"

ax_arg=""; stand_in=""; log_path=""; keep=0
die() { echo "lifecycle: $*" >&2; exit 2; }
while [[ $# -gt 0 ]]; do
  case "$1" in
    --ax) [[ $# -ge 2 ]] || die "--ax needs a path"; ax_arg="$2"; shift ;;
    --stand-in) [[ $# -ge 2 ]] || die "--stand-in needs a path"; stand_in="$2"; shift ;;
    --log) [[ $# -ge 2 ]] || die "--log needs a path"; log_path="$2"; shift ;;
    --keep) keep=1 ;;
    -h|--help) sed -n '2,40p' "${BASH_SOURCE[0]}"; exit 0 ;;
    *) die "unknown option: $1 (see --help)" ;;
  esac
  shift
done
[[ -n "$ax_arg" && -x "$ax_arg" ]] || die "refused: pass --ax <path to a slim ax>"
command -v python3 >/dev/null || die "refused: python3 is needed"
command -v git >/dev/null || die "refused: git is needed"
[[ -f "$FIXTURE" ]] || die "refused: the 2026.3.0 fixture is missing: $FIXTURE"
ax_bin="$(cd "$(dirname "$ax_arg")" && pwd)/$(basename "$ax_arg")"
ax_version="$("$ax_bin" version 2>/dev/null | head -1)"
[[ "$ax_version" == *"(headless)" ]] || die "refused: '$ax_version' does not end in (headless)"
[[ -z "$stand_in" || -f "$stand_in" ]] || die "refused: --stand-in $stand_in is not a file"
[[ -n "$log_path" ]] || log_path="$PWD/lifecycle-$(date -u +%Y%m%dT%H%M%SZ).log"
mkdir -p "$(dirname "$log_path")" || die "cannot create the log folder"
log_path="$(cd "$(dirname "$log_path")" && pwd)/$(basename "$log_path")"

real_home="${HOME:-}"
real_user="${USER:-$(id -un 2>/dev/null || true)}"
work="$(mktemp -d "${TMPDIR:-/tmp}/ax-lifecycle.XXXXXX")" || die "cannot create a temporary folder"
raw="$work/raw.log"
mkdir -p "$work/bin" "$work/home" "$work/fresh" "$work/upg-home" "$work/upg"
cp "$ax_bin" "$work/bin/ax"
AX="$work/bin/ax"
MARK="lifecycle-slow-$$"
if [[ -n "$stand_in" ]]; then
  cp "$stand_in" "$work/bin/claude"
else
  # The stand-in runtime: one result line; a prompt with "slow" keeps a child
  # process (with a marker in its command line) running for a long time.
  cat > "$work/bin/claude" <<SH
#!/bin/sh
case "\$1" in --version) echo "0.0.0 (stand-in)"; exit 0 ;; esac
# The prompt may come on stdin; read it without waiting for an open pipe.
input="\$(timeout 2 cat 2>/dev/null)"
case "\$* \$input" in
  *slow*) echo '{"type":"system","subtype":"init"}'; sh -c 'sleep 600 # $MARK' & wait ;;
  *) echo '{"type":"result","subtype":"success","result":"stand-in done","total_cost_usd":0,"num_turns":1}' ;;
esac
SH
fi
chmod +x "$work/bin/claude"

pids=()
finish() {
  local status=$?
  for pid in "${pids[@]:-}"; do [[ -n "$pid" ]] && kill -KILL "$pid" 2>/dev/null; done
  pkill -KILL -f "$MARK" 2>/dev/null
  wait 2>/dev/null
  exec 1>&3 2>&4
  cd / || true
  python3 -I - "$raw" "$log_path" "$real_home" "$real_user" "$work" "$(uname -n 2>/dev/null)" "$REPO" <<'PY'
import re, sys
raw, dest, home, user, work, host, repo = sys.argv[1:8]
try:
    text = open(raw, encoding="utf-8", errors="replace").read()
except FileNotFoundError:
    text = "(no log was written)\n"
for path, label in ((work, "<work>"), (repo, "<repo>")):
    if path:
        text = text.replace(path, label)
if home and len(home) > 1:
    text = text.replace(home, "~")
for name, label in ((user, "<user>"), (host, "<host>")):
    if name and len(name) > 2:
        text = re.sub(r"(?<![A-Za-z0-9])%s(?![A-Za-z0-9])" % re.escape(name), label, text)
patterns = [
    r"sk-ant-[A-Za-z0-9_\-]+", r"sk-[A-Za-z0-9_\-]{20,}",
    r"gh[pousr]_[A-Za-z0-9]{20,}", r"github_pat_[A-Za-z0-9_]{20,}",
    r"AKIA[0-9A-Z]{16}", r"eyJ[A-Za-z0-9_\-]+\.[A-Za-z0-9_\-]+\.[A-Za-z0-9_\-]+",
    r"(?i)bearer\s+[A-Za-z0-9._\-]{8,}",
    r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}",
    r"e2e-admin-[0-9a-f-]{36}",
]
for pattern in patterns:
    text = re.sub(pattern, "<redacted>", text)
open(dest, "w", encoding="utf-8").write(text)
PY
  if [[ $keep -eq 1 ]]; then echo "Kept: $work"; else rm -rf "$work"; fi
  [[ -f "$work.summary" ]] && cat "$work.summary" && rm -f "$work.summary"
  echo "Log (redacted): $log_path"
  exit "$status"
}
exec 3>&1 4>&2
exec >>"$raw" 2>&1
trap finish EXIT
trap 'exit 130' INT TERM

say() { echo "$*" >&3; echo "$*"; }
note() { echo "# $*"; }
# Run ax with its words and output in the log; stdout also goes to the caller.
axl() { echo "\$ ax $*"; timeout 120 "$AX" "$@" > "$work/axl.out" 2>&1; local s=$?
  cat "$work/axl.out"; echo "(exit $s)"; return $s; }
# SQL against a store, one value or rows as text. Read only.
sql() { python3 -I - "$1" "$2" <<'PY'
import sqlite3, sys
db, query = sys.argv[1], sys.argv[2]
try:
    c = sqlite3.connect("file:%s?mode=ro" % db, uri=True, timeout=10)
    rows = c.execute(query).fetchall()
    print("\n".join("|".join("" if v is None else str(v) for v in r) for r in rows))
except Exception as e:
    print("sql error: %s" % e)
PY
}
now_ms() { python3 -I -c 'import time; print(int(time.time()*1000))'; }
# Wait up to $1 seconds for the shell condition $2.
wait_for() { local secs="$1" cond="$2" i
  for ((i = 0; i < secs * 4; i++)); do eval "$cond" >/dev/null 2>&1 && return 0; sleep 0.25; done
  note "timed out after ${secs}s waiting for: $cond"; return 1; }

rows=(); passed=0
step() { local n="$1" name="$2" verdict="$3" detail="$4"
  rows+=("$(printf '%-2s %-15s %-5s %s' "$n" "$name" "$verdict" "$detail")")
  [[ "$verdict" == PASS ]] && passed=$((passed + 1))
  say "step $n $name: $verdict - $detail"; }

# Only this script's variables.
while IFS='=' read -r name _; do [[ "$name" == AX_* ]] && unset "$name"; done < <(env)
use_home() { export HOME="$1" AX_HOME_DIR="$1" AX_USAGE_DB="$1/usage.db" AX_TELEMETRY=0
  export AX_GLOBAL_DB="$1/.ax/global.db" AX_REMOTE_RUNTIME_DIR="$1/.ax/remote-mcp/runtime"; }
export PATH="$work/bin:$PATH"
git_project() { git init -q . && echo "lifecycle project" > README.md && git add README.md \
  && git -c user.email=lifecycle@example.invalid -c user.name=lifecycle commit -qm init; }

say "lifecycle: $ax_version, stand-in claude $(claude --version 2>&1 | head -1)"
note "recorded: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
note "os: $(uname -sm)"

# ---- 1 fresh install ---------------------------------------------------------
use_home "$work/home"
cd "$work/fresh" || exit 1
git_project
echo "\$ ax init . (output not logged)"; timeout 300 "$AX" init . </dev/null >/dev/null 2>&1; init=$?
note "ax init exit $init"
DB="$work/fresh/.ax/ax.db"
if [[ $init -eq 0 && -f "$DB" ]]; then
  step 1 fresh-install PASS "ax init exit 0, project store created"
else
  step 1 fresh-install FAIL "ax init exit $init, store present: $([[ -f $DB ]] && echo yes || echo no)"
fi

# ---- 2 upgrade from 2026.3.0 ------------------------------------------------
use_home "$work/upg-home"
cd "$work/upg" || exit 1
git_project
timeout 300 "$AX" init . </dev/null >/dev/null 2>&1; note "ax init (upgrade project) exit $?"
UDB="$work/upg/.ax/ax.db"
# The machine settings 2026.3.0 wrote: module never switched on, old limits.
mkdir -p "$work/upg-home/.ax"
echo '{"orchestration":{"defaultMaxCostUsd":1.5,"monthlyLimitUsd":50.0},"telemetry":{"enabled":false}}' \
  > "$work/upg-home/.ax/config.json"
python3 -I - "$UDB" "$FIXTURE" <<'PY'
import hashlib, json, sqlite3, sys
db, fixture = sys.argv[1:3]
c = sqlite3.connect(db)
for statement in open(fixture).read().split(";"):
    if statement.strip():
        c.execute(statement)
def canon(v): return json.dumps(v, sort_keys=True, separators=(",", ":"))
c.execute("INSERT INTO orch_agents (id, kind, parent, current_version, enabled, archived_at, created_at, updated_at) VALUES ('reviewer','agent',NULL,2,1,NULL,1000,2000)")
for n, body in enumerate([{"id":"reviewer","name":"Reviewer","vendor":"mock","instructions":"v1"},
                          {"id":"reviewer","name":"Reviewer","vendor":"mock","instructions":"v2"}]):
    text = canon(body)
    c.execute("INSERT INTO orch_agent_revisions (agent_id, version, body, content_hash, based_on, source, actor, created_at) VALUES ('reviewer',?,?,?,?,'cli','person',?)",
              (n + 1, text, hashlib.sha256(text.encode()).hexdigest(), n if n else None, 1000 + n))
c.executescript("""
INSERT INTO orch_runs (id, agent_id, agent_version, vendor, state, trigger_kind, reserved_usd, cost_usd, cost_kind, output, created_at, started_at, ended_at)
  VALUES ('r-done','reviewer',2,'mock','completed','manual',4.0,1.5,'reported','all done',50,51,60);
INSERT INTO orch_runs (id, agent_id, agent_version, vendor, state, trigger_kind, reserved_usd, error, created_at, started_at, ended_at)
  VALUES ('r-lost','reviewer',2,'mock','failed','manual',3.0,'exit 1',70,71,80);
INSERT INTO orch_run_events (run_id, seq, at, from_state, to_state, message) VALUES ('r-done',1,51,'queued','running','started');
INSERT INTO orch_run_logs (run_id, seq, at, stream, text) VALUES ('r-done',1,55,'stdout','line one');
INSERT INTO orch_audit (at, actor, action, subject, detail) VALUES (5,'person','agent.enable','reviewer','{}');
INSERT INTO orch_flags (key, value, updated_at) VALUES ('period_limits','{"maxRunsPerDay":10,"maxCostPerDayUsd":5,"maxCostPer30DaysUsd":40}',6);
INSERT INTO orch_flags (key, value, updated_at) VALUES ('kill_switch','off',6);
""")
c.commit()
PY
note "2026.3.0 fixture loaded: $(sql "$UDB" "select count(*) from sqlite_master where type='table' and name like 'orch_%'") orch_ tables"
counts() { sql "$UDB" "select (select count(*) from orch_agents)||','||(select count(*) from orch_agent_revisions)||','||(select count(*) from orch_runs)||','||(select count(*) from orch_run_events)||','||(select count(*) from orch_run_logs)||','||(select count(*) from orch_audit where at <= 7)"; }
before="$(counts)"; tables_before="$(sql "$UDB" "select group_concat(name) from (select name from sqlite_master where type='table' and name like 'orch_%' order by name)")"
note "rows before (agents,revisions,runs,events,logs,old audit): $before"
axl run list; off_list=$?
off_listed="$(grep -cE '^r-(done|lost) ' "$work/axl.out")"
off_panic="no"; grep -q "panicked" "$work/axl.out" && off_panic="yes"
axl agent run reviewer --prompt "while off" --no-wait; off_run=$?
tables_off="$(sql "$UDB" "select group_concat(name) from (select name from sqlite_master where type='table' and name like 'orch_%' order by name)")"
version_off="$(sql "$UDB" "select count(*) from sqlite_master where name='orch_schema_version'")"
axl settings set orchestration.enabled=true
axl run list --json > /dev/null
after="$(counts)"
version_on="$(sql "$UDB" "select max(step) from orch_schema_version")"
note "rows after (agents,revisions,runs,events,logs,old audit): $after; schema step $version_on"
axl run budget
tables_same="no"; [[ "$tables_off" == "$tables_before" ]] && tables_same="yes"
if [[ $off_run -ne 0 && "$tables_same" == yes && "$version_off" == 0 && "$off_listed" == 2 \
      && "$off_panic" == no && "$after" == "$before" && "$version_on" =~ ^[0-9]+$ ]]; then
  step 2 upgrade PASS "off: run refused, run list shows the 2 stored runs, no table added, no schema step; on: rows kept ($after), schema step $version_on"
else
  step 2 upgrade FAIL "off: run refused (exit $off_run), run list exit $off_list showed $off_listed of 2 stored runs (sqlx worker panic: $off_panic), orch_ tables unchanged: $tables_same, schema steps recorded while off: $version_off; on: rows $before -> $after, schema step $version_on"
fi

# ---- 3 migration report ------------------------------------------------------
axl agent migrate --dry-run --json; dry=$?
dry_out="$(cat "$work/axl.out")"
axl agent migrate --json; mig=$?
axl agent migrate --dry-run --json; again=$?
again_out="$(cat "$work/axl.out")"
policy_file="absent"; [[ -f "$work/upg/.agents/agents/reviewer.md" ]] && policy_file="present"
axl agent list
if [[ $dry -eq 0 && $mig -eq 0 && "$dry_out" == *reviewer* && "$dry_out" == *import* \
      && "$policy_file" == present && "$again_out" != *'"imported"'* ]]; then
  step 3 migration PASS "dry run names reviewer (imported), migration exit 0, .agents/agents/reviewer.md $policy_file, second dry run imports nothing"
else
  step 3 migration FAIL "dry exit $dry, migrate exit $mig, policy file $policy_file"
fi

# ---- 4 default off (fresh machine) -------------------------------------------
use_home "$work/home"
cd "$work/fresh" || exit 1
KEY="e2e-admin-$(python3 -I -c 'import uuid; print(uuid.uuid4())')"
SHA="$(printf '%s' "$KEY" | sha256sum | cut -d' ' -f1)"
cat > "$work/remote.json" <<JSON
{"public_url":"https://ax.example.test","oauth":{"built_in":true,"issuer":"https://ax.example.test/oauth","jwks_uri":"https://ax.example.test/oauth/jwks"},
 "projects":[{"id":"fresh","root":"$work/fresh","subjects":["owner"]}],
 "api_keys":[{"id":"admin","sha256":"$SHA","projects":["fresh"],"write":true,"admin":true}]}
JSON
start_server() { # start_server <log>
  echo "\$ ax mcp remote serve --config remote.json --port 0 (background, log $1)"
  "$AX" mcp remote serve --config "$work/remote.json" --port 0 > "$1" 2>&1 &
  server=$!; pids+=("$server")
  wait_for 60 "grep -q local_url '$1'"; }
lease_live() { [[ "$(sql "$DB" "select count(*) from orch_service_lease where expires_at > $(now_ms)")" == 1 ]]; }
lease_row() { sql "$DB" "select owner, host, fencing, expires_at > $(now_ms) from orch_service_lease"; }
start_server "$work/remote-1.log"; up=$?
sleep 4
axl settings get; enabled_line="$(grep -E '^orchestration\.enabled = ' "$work/axl.out")"
axl event emit custom.lifecycle --payload '{"while":"off"}'; emit_off=$?
orch_tables="$(sql "$DB" "select count(*) from sqlite_master where type='table' and name like 'orch_%'")"
lease_off="none"; [[ "$orch_tables" != 0 ]] && lease_off="$(lease_row)"
if [[ $up -eq 0 && "$enabled_line" == "orchestration.enabled = false"* && $emit_off -ne 0 && "$orch_tables" == 0 ]]; then
  step 4 default-off PASS "server up; '$enabled_line'; event emit refused (exit $emit_off); no orch_ table, no lease"
else
  step 4 default-off FAIL "server up: $up, '$enabled_line', emit exit $emit_off, orch_ tables $orch_tables, lease $lease_off"
fi

# ---- 5 activation --------------------------------------------------------------
axl settings set orchestration.enabled=true; act=$?
axl settings get
on_line="$(grep -E '^orchestration\.enabled = ' "$work/axl.out")"
auto_line="$(grep -E '^orchestration\.autoStart = ' "$work/axl.out")"
if [[ $act -eq 0 && "$on_line" == "orchestration.enabled = true"* && "$auto_line" == "orchestration.autoStart = true"* ]]; then
  step 5 activation PASS "ax settings set orchestration.enabled=true exit 0; '$on_line'; '$auto_line' (the default)"
else
  step 5 activation FAIL "exit $act; '$on_line'; '$auto_line'"
fi

# ---- 6 automatic start under ax mcp remote serve -----------------------------
t0=$(date +%s)
wait_for 30 lease_live; took=$(( $(date +%s) - t0 ))
note "lease: $(lease_row) after ${took}s"
cat > "$work/agent.yaml" <<YAML
id: life
name: life
description: lifecycle agent
instructions: Answer briefly.
vendor: claude
budget: { maxTurns: 2 }
executionPolicy: { timeoutSecs: 900, maxRetries: 0 }
grants: { network: unenforced-accepted, filesystem: unenforced-accepted, tools: unenforced-accepted, git: unenforced-accepted, deploy: unenforced-accepted }
YAML
axl agent create "$work/agent.yaml"
axl agent enable life
at=$(( ($(date +%s) + 4) * 1000 ))
printf 'id: life-once\nagent: life\ntrigger:\n  kind: once\n  at: %s\nprompt: say ok\n' "$at" > "$work/once.yaml"
axl schedule create "$work/once.yaml" --create
axl schedule resume life-once
fired() { [[ "$(sql "$DB" "select state from orch_runs where schedule_id='life-once' order by created_at desc limit 1")" == completed ]]; }
wait_for 60 fired; fire_ok=$?
fire_row="$(sql "$DB" "select substr(id,1,8), state, trigger_kind from orch_runs where schedule_id='life-once'")"
note "schedule run: $fire_row"
pgrep -fa "ax schedule serve" >/dev/null && manual="yes" || manual="no"
if lease_live && [[ $fire_ok -eq 0 && "$manual" == no ]]; then
  step 6 auto-start PASS "lease taken ${took}s after activation, no ax schedule serve; once schedule fired, run completed ($fire_row)"
else
  step 6 auto-start FAIL "lease live: $(lease_live && echo yes || echo no), schedule run: ${fire_row:-none}"
fi

# ---- 7 deactivation ------------------------------------------------------------
axl settings set orchestration.enabled=false
wait_for 20 '! lease_live'; off=$?
note "lease: $(lease_row)"
axl worker status
if [[ $off -eq 0 ]] && kill -0 "$server" 2>/dev/null; then
  step 7 deactivation PASS "lease released while the server keeps running"
else
  step 7 deactivation FAIL "lease still live or server gone"
fi

# ---- 8 shutdown (SIGTERM) ------------------------------------------------------
axl settings set orchestration.enabled=true
wait_for 30 lease_live; relead=$?
note "lease before SIGTERM: $(lease_row)"
kill -TERM "$server"; t0=$(date +%s)
wait "$server"; code=$?; secs=$(( $(date +%s) - t0 ))
note "server exit $code after ${secs}s"
tail -5 "$work/remote-1.log"
if [[ $relead -eq 0 && $code -eq 0 ]] && ! lease_live; then
  step 8 shutdown PASS "SIGTERM: exit 0 after ${secs}s, lease released"
else
  step 8 shutdown FAIL "re-lead $relead, exit $code after ${secs}s, lease live: $(lease_live && echo yes || echo no)"
fi

# ---- 9 restart and recovery after kill -9 ------------------------------------
cat > "$work/slow.yaml" <<YAML
id: slow
name: slow
description: lifecycle slow agent
instructions: Take your time.
vendor: claude
budget: { maxTurns: 2 }
executionPolicy: { timeoutSecs: 900, maxRetries: 0 }
grants: { network: unenforced-accepted, filesystem: unenforced-accepted, tools: unenforced-accepted, git: unenforced-accepted, deploy: unenforced-accepted }
YAML
axl agent create "$work/slow.yaml"
axl agent enable slow
start_server "$work/remote-2.log"
wait_for 30 lease_live
old_owner="$(sql "$DB" "select owner from orch_service_lease")"
axl agent run slow --prompt "slow please" --no-wait --json
slow_id="$(python3 -I -c 'import json,sys; print(json.load(open(sys.argv[1]))["id"])' "$work/axl.out" 2>/dev/null)"
note "slow run: $slow_id"
wait_for 60 "pgrep -f '$MARK'"
state_of() { sql "$DB" "select state from orch_runs where id='$slow_id'"; }
note "state before the crash: $(state_of)"
kill -KILL "$server"; wait "$server" 2>/dev/null
pgrep -f "$MARK" >/dev/null && note "after the crash the agent's process still runs (until recovery)"
t0=$(date +%s); restarted=1
# The killed server's publication lease may hold a restart back for a while.
for _ in $(seq 1 30); do
  start_server "$work/remote-3.log" && { restarted=0; break; }
  kill -KILL "$server" 2>/dev/null; wait "$server" 2>/dev/null; sleep 2
done
note "restarted: $restarted after $(( $(date +%s) - t0 ))s"
retaken() { [[ "$(sql "$DB" "select count(*) from orch_service_lease where expires_at > $(now_ms) and owner <> '$old_owner'")" == 1 ]]; }
wait_for 120 retaken; retake=$?
ended() { case "$(state_of)" in unknown_outcome|interrupted|failed|cancelled) return 0 ;; *) return 1 ;; esac; }
wait_for 120 ended
final="$(state_of)"; secs=$(( $(date +%s) - t0 ))
note "after recovery: run $final, lease $(lease_row), ${secs}s after the restart began"
sleep 2
pgrep -f "$MARK" >/dev/null && tree="left running" || tree="stopped"
again="$(sql "$DB" "select count(*) from orch_runs where agent_id='slow'")"
axl run show "$slow_id"
if [[ $restarted -eq 0 && $retake -eq 0 && "$final" == unknown_outcome && "$tree" == stopped && "$again" == 1 ]]; then
  step 9 recovery PASS "new server leads again; run $final, process tree $tree, not run again (${secs}s)"
else
  step 9 recovery FAIL "restarted $restarted, lease retaken $retake, run ${final:-?}, tree $tree, slow runs $again"
fi
kill -TERM "$server" 2>/dev/null; wait "$server" 2>/dev/null

{
  echo "== lifecycle summary ($ax_version, Linux $(uname -m)) =="
  printf '%-2s %-15s %-5s %s\n' "#" step result detail
  for r in "${rows[@]}"; do echo "$r"; done
  echo "$passed of ${#rows[@]} steps passed"
} > "$work.summary"
cat "$work.summary"
[[ $passed -eq ${#rows[@]} ]] && exit 0 || exit 1
