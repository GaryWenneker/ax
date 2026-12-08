#!/usr/bin/env bash
# SPEC-12 V3 / AOO-12-03: the orchestration path end to end against a real
# Claude Code install. It COSTS MONEY and uses your Claude Code login, so it
# runs only on the owner's machine and only with --yes.
#
#   bash docs/specs/agent-orchestration-overhaul/evidence/12/record-e2e.sh --yes [--cap 2]
#
# Steps, in order (each prints its run id and outcome):
#    1 create     ax agent create + ax agent enable
#    2 sync       ax agent sync --agent e2e-main (the .claude/agents file)
#    3 manual     ax agent run e2e-main
#    4 scheduled  a `once` schedule due in a few seconds, then ax schedule serve --once
#    5 event      an event schedule on custom.e2e, ax event emit, ax schedule serve --once
#    6 workflow   two agent nodes in parallel and a wait node that joins them
#    7 approval   an agent with requiresApproval, ax run approve, then the run
#    8 budget     an agent limit below the agent's per-run reserve refuses the run
#    9 cancel     a long run, cancelled with ax run cancel while it runs
#   10 timeout    a long run of an agent with timeoutSecs 3
#   11 replay     ax run replay of the manual run
#
# Cost cap (both are set and read back before the first run; the script stops
# when either cannot be set):
#   - an installation money limit per calendar month: USD 5 by default, lower
#     with --cap (1 to 5). It is never above 5 unless this file is edited
#     (MAX_CAP below). It is checked before every run with the run's reserve.
#   - a per-run budget.maxCostUsd on every agent: the cap / 10, at most 0.25.
#     ax checks it after a run against the cost Claude Code reported, so one
#     run can pass it; the installation limit then refuses the runs after.
#     The total can pass the cap by at most what one run overspends.
#   - an installation limit of 30 runs per UTC day.
#
# Isolation: everything happens in a new temporary folder: its own HOME
# (AX_HOME_DIR, ~/.ax, the machine settings and the installation limit) and a
# new Git project. No other project and no ax state of yours is read or
# changed. The run's process gets HOME from ax, so Claude Code would not find
# your login there: the agents name CLAUDE_CONFIG_DIR in executionPolicy.env
# with the grant env:CLAUDE_CONFIG_DIR, and it points at your Claude Code
# folder (default ~/.claude; --claude-config-dir to change it). Claude Code
# writes its own session files there, as any claude run does. With
# --pass-api-key the agents also get ANTHROPIC_API_KEY from your environment
# the same way (use it when you log in with an API key).
#
# Options:
#   --yes                    required: you accept the paid calls
#   --cap <usd>              total cap, 1 to 5 (default 5)
#   --model <name>           the model the agents ask for (default: haiku)
#   --ax <path>              the ax to test (default: ax on PATH); its
#                            `ax version` must end in "(headless)"
#   --stand-in <path>        put this file first on PATH as `claude`: no paid
#                            call (used to test this script)
#   --claude-config-dir <d>  CLAUDE_CONFIG_DIR for the runs (default ~/.claude)
#   --pass-api-key           also pass ANTHROPIC_API_KEY to the runs
#   --log <path>             where the redacted log goes
#                            (default: ./record-e2e-<UTC time>.log)
#   --keep                   keep the temporary folder
#
# Output: the redacted log, whose path is printed at the end, with a table
# step -> run id -> state -> outcome. Send the log back; nothing is uploaded.
set -uo pipefail

MAX_CAP=5
MIN_CAP=1

yes=0; cap="$MAX_CAP"; model="haiku"; ax_arg=""; stand_in=""; claude_dir=""
pass_key=0; log_path=""; keep=0
die() { echo "record-e2e: $*" >&2; exit 2; }
while [[ $# -gt 0 ]]; do
  case "$1" in
    --yes) yes=1 ;;
    --cap) [[ $# -ge 2 ]] || die "--cap needs a value"; cap="$2"; shift ;;
    --model) [[ $# -ge 2 ]] || die "--model needs a value"; model="$2"; shift ;;
    --ax) [[ $# -ge 2 ]] || die "--ax needs a path"; ax_arg="$2"; shift ;;
    --stand-in) [[ $# -ge 2 ]] || die "--stand-in needs a path"; stand_in="$2"; shift ;;
    --claude-config-dir) [[ $# -ge 2 ]] || die "--claude-config-dir needs a path"; claude_dir="$2"; shift ;;
    --pass-api-key) pass_key=1 ;;
    --log) [[ $# -ge 2 ]] || die "--log needs a path"; log_path="$2"; shift ;;
    --keep) keep=1 ;;
    -h|--help) sed -n '2,60p' "${BASH_SOURCE[0]}"; exit 0 ;;
    *) die "unknown option: $1 (see --help)" ;;
  esac
  shift
done

# ---- refusals, before anything is created ----------------------------------
if [[ $yes -ne 1 ]]; then
  echo "record-e2e: refused: this makes paid Claude Code calls with your login (up to USD $cap). Run again with --yes." >&2
  exit 2
fi
command -v python3 >/dev/null || die "refused: python3 is needed to read JSON and redact the log"
command -v git >/dev/null || die "refused: git is needed for the throwaway project"
python3 -I -c 'import sys; c=float(sys.argv[1]); sys.exit(0 if c==c and c>0 else 1)' "$cap" 2>/dev/null \
  || die "refused: --cap must be a number above 0, got '$cap'"
python3 -I -c 'import sys; sys.exit(0 if float(sys.argv[1]) <= float(sys.argv[2]) else 1)' "$cap" "$MAX_CAP" \
  || die "refused: --cap $cap is above the hard cap of USD $MAX_CAP; lower it (raising it means editing MAX_CAP in this file)"
python3 -I -c 'import sys; sys.exit(0 if float(sys.argv[1]) >= float(sys.argv[2]) else 1)' "$cap" "$MIN_CAP" \
  || die "refused: --cap $cap is below USD $MIN_CAP, too little for the 9 runs and their per-run reserve"
per_run=$(python3 -I -c 'import sys; print("%.2f" % min(0.25, float(sys.argv[1]) / 10))' "$cap")
budget_limit="0.01"   # the agent limit of step 8, below the per-run reserve

if [[ -n "$ax_arg" ]]; then ax_bin="$ax_arg"; else ax_bin="$(command -v ax || true)"; fi
[[ -n "$ax_bin" && -x "$ax_bin" ]] || die "refused: no ax binary (put ax on PATH or pass --ax)"
ax_bin="$(cd "$(dirname "$ax_bin")" && pwd)/$(basename "$ax_bin")"
ax_version="$("$ax_bin" version 2>/dev/null | head -1)"
[[ "$ax_version" == *"(headless)" ]] || die "refused: '$ax_bin version' says '$ax_version', which does not end in (headless)"

real_home="${HOME:-}"
real_user="${USER:-$(id -un 2>/dev/null || true)}"
if [[ -n "$stand_in" ]]; then
  [[ -f "$stand_in" ]] || die "refused: --stand-in $stand_in is not a file"
  mode="stand-in"
else
  command -v claude >/dev/null || die "refused: claude is not on PATH (or pass --stand-in)"
  mode="real"
  [[ -n "$claude_dir" ]] || claude_dir="$real_home/.claude"
  [[ -d "$claude_dir" ]] || die "refused: the Claude Code folder $claude_dir does not exist (pass --claude-config-dir)"
  if [[ $pass_key -eq 1 && -z "${ANTHROPIC_API_KEY:-}" ]]; then
    die "refused: --pass-api-key without ANTHROPIC_API_KEY in the environment"
  fi
fi
[[ -n "$log_path" ]] || log_path="$PWD/record-e2e-$(date -u +%Y%m%dT%H%M%SZ).log"
log_dir="$(dirname "$log_path")"
mkdir -p "$log_dir" || die "refused: cannot create $log_dir"
log_path="$(cd "$log_dir" && pwd)/$(basename "$log_path")"

# ---- the throwaway installation ---------------------------------------------
work="$(mktemp -d "${TMPDIR:-/tmp}/ax-e2e.XXXXXX")" || die "cannot create a temporary folder"
raw="$work/raw.log"
mkdir -p "$work/home" "$work/bin" "$work/proj"
# A copy, so a rebuild of the original during the run changes nothing.
cp "$ax_bin" "$work/bin/ax"
AX="$work/bin/ax"
if [[ "$mode" == "stand-in" ]]; then
  cp "$stand_in" "$work/bin/claude"; chmod +x "$work/bin/claude"
  claude_dir="$work/claude-config"; mkdir -p "$claude_dir"
fi
claude_version="$(claude_path="$work/bin:$PATH"; PATH="$claude_path" claude --version 2>&1 | head -1)"

bg_pids=()
finish() {
  local status=$?
  for pid in "${bg_pids[@]:-}"; do [[ -n "$pid" ]] && kill "$pid" 2>/dev/null; done
  wait 2>/dev/null
  exec 1>&3 2>&4 5>&-
  cd / || true
  python3 -I - "$raw" "$log_path" "$real_home" "$real_user" "$work" "$(uname -n 2>/dev/null)" <<'PY'
import re, sys
raw, dest, home, user, work, host = sys.argv[1:7]
try:
    text = open(raw, encoding="utf-8", errors="replace").read()
except FileNotFoundError:
    text = "(no log was written)\n"
if work:
    text = text.replace(work, "<work>")
if home and len(home) > 1:
    text = text.replace(home, "~")
for name, label in ((user, "<user>"), (host, "<host>")):
    if name and len(name) > 2:
        text = re.sub(r"(?<![A-Za-z0-9])%s(?![A-Za-z0-9])" % re.escape(name), label, text)
patterns = [
    r"sk-ant-[A-Za-z0-9_\-]+", r"sk-[A-Za-z0-9_\-]{20,}",
    r"gh[pousr]_[A-Za-z0-9]{20,}", r"github_pat_[A-Za-z0-9_]{20,}",
    r"glpat-[A-Za-z0-9_\-]{10,}", r"xox[abposr]-[A-Za-z0-9\-]{10,}",
    r"AKIA[0-9A-Z]{16}", r"eyJ[A-Za-z0-9_\-]+\.[A-Za-z0-9_\-]+\.[A-Za-z0-9_\-]+",
    r"(?i)bearer\s+[A-Za-z0-9._\-]{8,}",
    r"(?i)((?:api[_-]?key|token|secret|password|passwd|authorization)[\"']?\s*[:=]\s*[\"']?)[^\s\"',}]{6,}",
    r"[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}",
    r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----",
]
for pattern in patterns:
    text = re.sub(pattern, lambda m: (m.group(1) if m.re.groups else "") + "<redacted>", text)
open(dest, "w", encoding="utf-8").write(text)
PY
  if [[ $keep -eq 1 ]]; then echo "Kept the temporary folder: $work"; else rm -rf "$work"; fi
  echo
  [[ -f "$work.summary" ]] && cat "$work.summary" && rm -f "$work.summary"
  echo "Log (redacted): $log_path"
  exit "$status"
}
exec 3>&1 4>&2
exec >>"$raw" 2>&1
exec 5>>"$raw"
trap finish EXIT
trap 'exit 130' INT TERM

say() { echo "$*" >&3; echo "$*"; }
note() { echo "# $*"; }
# Run ax, with every word and its output in the log (fd 5), whatever the
# caller does with stdout.
axl() { echo "\$ ax $*" >&5; timeout 300 "$AX" "$@" > "$work/axl.out" 2>&1; local s=$?
  cat "$work/axl.out" >&5; echo "(exit $s)" >&5; cat "$work/axl.out"; return $s; }
# Run ax and keep its stdout in a file; the log gets both streams.
axj() { local out="$1"; shift; echo "\$ ax $*" >&5; timeout 300 "$AX" "$@" > "$out" 2>&5; local s=$?
  cat "$out" >&5; echo >&5; echo "(exit $s)" >&5; return $s; }
# jq-like: jget <file> <python expression on d>
jget() { python3 -I -c 'import json,sys
try:
    d=json.load(open(sys.argv[1]))
    v=eval(sys.argv[2], {"d": d})
    print("" if v is None else v)
except Exception:
    print("")' "$1" "$2"; }
# A run's state, without logging (the cancel step polls it).
state_of() { timeout 60 "$AX" run show "$1" --json > "$work/state.json" 2>/dev/null; jget "$work/state.json" 'd["run"]["state"]'; }

# Unset every ax variable of the caller, then point everything at the work folder.
while IFS='=' read -r name _; do
  [[ "$name" == AX_* ]] && unset "$name"
done < <(env)
export HOME="$work/home" AX_HOME_DIR="$work/home" AX_USAGE_DB="$work/home/usage.db" AX_TELEMETRY=0
export AX_GLOBAL_DB="$work/home/.ax/global.db" AX_REMOTE_RUNTIME_DIR="$work/home/.ax/remote-mcp/runtime"
export PATH="$work/bin:$PATH" CLAUDE_CONFIG_DIR="$claude_dir"
cd "$work/proj" || exit 1

summary_rows=()
# Steps record: number, name, run id, state, expected.
record() { local n="$1" name="$2" id="$3" state="$4" expected="$5"
  local verdict="ok"; [[ "$state" == "$expected" ]] || verdict="UNEXPECTED"
  summary_rows+=("$(printf '%-3s %-10s %-34s %-26s %-26s %s' "$n" "$name" "${id:--}" "${state:--}" "$expected" "$verdict")")
  say "step $n $name: ${id:--} -> ${state:--} (expected $expected): $verdict"
}

say "record-e2e: mode $mode, cap USD $cap, per-run maxCostUsd $per_run, model ${model:-default}"
note "recorded: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
note "os: $(uname -sm)"
note "ax version: $ax_version"
note "claude --version: $claude_version"
note "mode: $mode"

# ---- setup --------------------------------------------------------------------
git init -q . && echo "throwaway project for record-e2e" > README.md && git add README.md \
  && git -c user.email=e2e@example.invalid -c user.name=e2e commit -qm init
echo "$ ax init . (output not logged)"; timeout 300 "$AX" init . </dev/null >/dev/null 2>&1; note "ax init exit $?"
axl settings set orchestration.enabled=true orchestration.defaultRuntime=claude \
  orchestration.autoStart=false orchestration.maxConcurrency=2 || { say "refused: cannot switch orchestration on"; exit 3; }

# The cost cap. Nothing runs before both parts are set and read back.
axl run budget --scope installation --period month --max-cost "$cap"
axl run budget --scope installation --period day --max-runs 30
axj "$work/limits.json" run budget --json >/dev/null
set_cap=$(jget "$work/limits.json" '[l["maxCostUsd"] for l in d["limits"] if l.get("scope")=="installation" and l.get("period")=="month"][0]')
if ! python3 -I -c 'import sys; sys.exit(0 if sys.argv[1] and abs(float(sys.argv[1])-float(sys.argv[2]))<1e-9 else 1)' "$set_cap" "$cap"; then
  say "refused: the installation money limit could not be set (read back: '${set_cap}')"; exit 3
fi
say "cap: installation money limit USD $set_cap per month is set"

env_list="CLAUDE_CONFIG_DIR"; grants='"env:CLAUDE_CONFIG_DIR": unenforced-accepted'
if [[ $pass_key -eq 1 ]]; then env_list="$env_list, ANTHROPIC_API_KEY"; grants="$grants, \"env:ANTHROPIC_API_KEY\": unenforced-accepted"; fi
agent_file() { # agent_file <id> <timeoutSecs> [requiresApproval]
  {
    echo "id: $1"
    echo "name: $1"
    echo "description: record-e2e agent $1"
    echo "instructions: Answer as briefly as you can. Do not use tools."
    echo "vendor: claude"
    [[ -n "$model" ]] && echo "model: $model"
    echo "tools: { allow: [Read] }"
    echo "budget: { maxTurns: 2, maxCostUsd: $per_run }"
    echo "executionPolicy: { timeoutSecs: $2, maxRetries: 0${3:+, requiresApproval: true}, env: [$env_list] }"
    # Claude Code cannot enforce these restrictions; without the grants every run is blocked.
    echo "grants: { network: unenforced-accepted, filesystem: unenforced-accepted, tools: unenforced-accepted, git: unenforced-accepted, deploy: unenforced-accepted, $grants }"
  } > "$work/$1.yaml"
}
make_agent() { # make_agent <id> <timeoutSecs> [approval]; prints nothing, returns status
  agent_file "$@"
  axl agent create "$work/$1.yaml" --json >/dev/null && axl agent enable "$1" || return 1
  axj "$work/agent.json" agent show "$1" --json >/dev/null
  local got; got=$(jget "$work/agent.json" 'd["definition"]["budget"]["maxCostUsd"]')
  python3 -I -c 'import sys; sys.exit(0 if sys.argv[1] and abs(float(sys.argv[1])-float(sys.argv[2]))<1e-9 else 1)' "$got" "$per_run" \
    || { say "refused: agent $1 has no per-run maxCostUsd (read back: '$got')"; return 1; }
}
prompt_ok="Reply with the single word OK."
prompt_long="Count from 1 to 400, one number per line, and nothing else."

# ---- 1 create -------------------------------------------------------------------
if make_agent e2e-main 120; then
  ver=$(jget "$work/agent.json" 'd["version"]'); en=$(jget "$work/agent.json" 'str(d["enabled"]).lower()')
  say "cap: agent e2e-main has budget.maxCostUsd $per_run"
  record 1 create "agent:e2e-main@v$ver" "enabled=$en" "enabled=true"
else
  record 1 create "" "not created" "enabled=true"; exit 3
fi

# ---- 2 sync ---------------------------------------------------------------------
axj "$work/sync.json" agent sync --agent e2e-main --json >/dev/null
sync_status=$(jget "$work/sync.json" 'd[0]["status"]')
sync_file="absent"; [[ -f .claude/agents/e2e-main.md ]] && sync_file="present"
note "sync status: $sync_status; .claude/agents/e2e-main.md is $sync_file"
[[ -f .claude/agents/e2e-main.md ]] && cat .claude/agents/e2e-main.md
record 2 sync "file:.claude/agents/e2e-main.md" "file $sync_file" "file present"

# ---- 3 manual -------------------------------------------------------------------
axj "$work/manual.json" agent run e2e-main --prompt "$prompt_ok" --json >/dev/null
manual_id=$(jget "$work/manual.json" 'd["id"]')
note "cost: $(jget "$work/manual.json" 'd["costUsd"]') ($(jget "$work/manual.json" 'd["costKind"]')), turns $(jget "$work/manual.json" 'd["turns"]')"
axl run snapshot "$manual_id" --json >/dev/null
record 3 manual "$manual_id" "$(jget "$work/manual.json" 'd["state"]')" completed

# ---- 4 scheduled ----------------------------------------------------------------
at=$(( ($(date +%s) + 3) * 1000 ))
printf 'id: e2e-once\nagent: e2e-main\ntrigger:\n  kind: once\n  at: %s\nprompt: %s\n' "$at" "$prompt_ok" > "$work/once.yaml"
axl schedule create "$work/once.yaml" --create >/dev/null
axl schedule resume e2e-once
sleep 4
axl schedule serve --once
axj "$work/once.json" schedule show e2e-once --json >/dev/null
sched_id=$(jget "$work/once.json" 'd["schedule"] and (d.get("lastFire") or {}).get("runId")')
sched_state=""; [[ -n "$sched_id" ]] && sched_state=$(state_of "$sched_id")
record 4 scheduled "$sched_id" "$sched_state" completed

# ---- 5 event --------------------------------------------------------------------
printf 'id: e2e-on-event\nagent: e2e-main\ntrigger:\n  kind: event\n  eventType: custom.e2e\nprompt: %s\n' "$prompt_ok" > "$work/event.yaml"
axl schedule create "$work/event.yaml" --create >/dev/null
axl schedule resume e2e-on-event
axj "$work/emit.json" event emit custom.e2e --payload '{"step":"event"}' --source record-e2e --key "e2e-$(date +%s)" --json >/dev/null
event_id=$(jget "$work/emit.json" 'd["id"]')
note "event id: $event_id"
axl schedule serve --once
axj "$work/event-runs.json" run list --event "$event_id" --json >/dev/null
event_run=$(jget "$work/event-runs.json" 'd[0]["id"] if d else ""')
axl event show "$event_id"
event_state=""; [[ -n "$event_run" ]] && event_state=$(state_of "$event_run")
record 5 event "$event_run" "$event_state" completed

# ---- 6 workflow (two nodes in parallel, joined by a wait node) -----------------
cat > "$work/flow.yaml" <<YAML
id: e2e-parallel
name: record-e2e parallel
nodes:
  - { id: left, kind: agent, agent: e2e-main, prompt: "Reply with the single word LEFT." }
  - { id: right, kind: agent, agent: e2e-main, prompt: "Reply with the single word RIGHT." }
  - { id: join, kind: wait, needs: [left, right], secs: 1 }
YAML
axl workflow validate "$work/flow.yaml"
axl workflow create "$work/flow.yaml" --create
axj "$work/wf.json" workflow run e2e-parallel --input "record-e2e" --json >/dev/null
wf_id=$(jget "$work/wf.json" 'd["id"]')
wf_state=""
for _ in $(seq 1 60); do
  [[ -n "$wf_id" ]] || break
  axl schedule serve --once
  axj "$work/wf.json" workflow status "$wf_id" --json >/dev/null
  wf_state=$(jget "$work/wf.json" 'd["state"]')
  [[ "$wf_state" == completed || "$wf_state" == failed || "$wf_state" == cancelled ]] && break
  sleep 1
done
left=$(jget "$work/wf.json" '[n["runId"] for n in d["nodes"] if n["node"]=="left"][0]')
right=$(jget "$work/wf.json" '[n["runId"] for n in d["nodes"] if n["node"]=="right"][0]')
overlap="unknown"
if [[ -n "$left" && -n "$right" ]]; then
  axj "$work/l.json" run show "$left" --json >/dev/null; axj "$work/r.json" run show "$right" --json >/dev/null
  overlap=$(python3 -I -c 'import json,sys
a=json.load(open(sys.argv[1]))["run"]; b=json.load(open(sys.argv[2]))["run"]
ok=all(x.get(k) for x in (a,b) for k in ("startedAt","endedAt"))
print(("yes" if a["startedAt"]<b["endedAt"] and b["startedAt"]<a["endedAt"] else "no") if ok else "unknown")' "$work/l.json" "$work/r.json" 2>/dev/null)
fi
say "step 6 workflow: node runs left=$left right=$right; the two ran at the same time: $overlap"
record 6 workflow "$wf_id" "$wf_state/parallel=$overlap" "completed/parallel=yes"

# ---- 7 approval -----------------------------------------------------------------
make_agent e2e-approve 120 yes || exit 3
axj "$work/appr.json" agent run e2e-approve --prompt "$prompt_ok" --no-wait --json >/dev/null
appr_id=$(jget "$work/appr.json" 'd["id"]')
note "state before approval: $(jget "$work/appr.json" 'd["state"]')"
waited=$(jget "$work/appr.json" 'd["state"]')
axl run approve "$appr_id"
axl schedule serve --once
appr_state=$(state_of "$appr_id")
say "step 7 approval: before approval the run was $waited"
[[ "$waited" == waiting_for_approval ]] || appr_state="$appr_state (never waited)"
record 7 approval "$appr_id" "$appr_state" completed

# ---- 8 budget refusal -----------------------------------------------------------
make_agent e2e-capped 120 || exit 3
axl run budget --scope agent --target e2e-capped --period day --max-cost "$budget_limit"
axj "$work/budget.json" agent run e2e-capped --prompt "$prompt_ok" --json >/dev/null
budget_id=$(jget "$work/budget.json" 'd["id"]')
axl run show "$budget_id"
record 8 budget "$budget_id" "$(jget "$work/budget.json" 'd["state"]')" budget_exceeded

# ---- 9 cancel -------------------------------------------------------------------
axj "$work/cancel.json" agent run e2e-main --prompt "$prompt_long" --no-wait --json >/dev/null
cancel_id=$(jget "$work/cancel.json" 'd["id"]')
echo "\$ ax schedule serve --once (in the background)"
timeout 300 "$AX" schedule serve --once > "$work/serve-cancel.out" 2>&1 &
bg_pids+=("$!"); serve_pid=$!
cancel_seen=""
for _ in $(seq 1 120); do
  cancel_seen=$(state_of "$cancel_id")
  [[ "$cancel_seen" == running ]] && break
  case "$cancel_seen" in completed|failed|timed_out|cancelled|budget_exceeded) break ;; esac
  sleep 0.5
done
note "state when cancelled: $cancel_seen"
axl run cancel "$cancel_id"
cancel_state=""
for _ in $(seq 1 60); do
  cancel_state=$(state_of "$cancel_id")
  [[ "$cancel_state" == cancelling || "$cancel_state" == running ]] || break
  sleep 1
done
wait "$serve_pid" 2>/dev/null; cat "$work/serve-cancel.out"
say "step 9 cancel: the run was $cancel_seen when the cancel was sent"
[[ "$cancel_seen" == running ]] || cancel_state="$cancel_state (not running at cancel)"
record 9 cancel "$cancel_id" "$cancel_state" cancelled

# ---- 10 timeout -----------------------------------------------------------------
make_agent e2e-timeout 3 || exit 3
axj "$work/timeout.json" agent run e2e-timeout --prompt "$prompt_long" --json >/dev/null
timeout_id=$(jget "$work/timeout.json" 'd["id"]')
note "timeout error: $(jget "$work/timeout.json" 'd["error"]')"
record 10 timeout "$timeout_id" "$(jget "$work/timeout.json" 'd["state"]')" timed_out

# ---- 11 replay ------------------------------------------------------------------
replay_id=""; replay_state=""
if [[ -n "$manual_id" ]]; then
  # The replay of a real runtime run needs the same acceptance as its start
  # (RD-5): the runtime enforces no tool or path limits of its own.
  axj "$work/replay.json" run replay "$manual_id" --accept-unenforced --json >/dev/null
  replay_id=$(jget "$work/replay.json" 'd["id"]')
  replay_state=$(jget "$work/replay.json" 'd["state"]')
  note "replay error: $(jget "$work/replay.json" 'd["error"]')"
fi
record 11 replay "$replay_id" "$replay_state" completed

# ---- totals ---------------------------------------------------------------------
axl run budget
axj "$work/all.json" run list --limit 100 --json >/dev/null
total=$(python3 -I -c 'import json,sys
runs=json.load(open(sys.argv[1]))
rep=[r["costUsd"] for r in runs if r.get("costKind")=="reported" and r.get("costUsd") is not None]
unk=sum(1 for r in runs if r.get("costKind")!="reported")
print("runs %d; reported cost USD %.4f over %d runs; %d runs of unknown cost" % (len(runs), sum(rep), len(rep), unk))' "$work/all.json")
say "totals: $total"

ok=0; for r in "${summary_rows[@]}"; do [[ "$r" == *" ok" ]] && ok=$((ok+1)); done
{
  echo "== summary (mode $mode, cap USD $cap, per-run maxCostUsd $per_run) =="
  printf '%-3s %-10s %-34s %-26s %-26s %s\n' "#" step "run id" state expected outcome
  for r in "${summary_rows[@]}"; do echo "$r"; done
  echo "$ok of ${#summary_rows[@]} steps as expected; $total"
} > "$work.summary"
cat "$work.summary"
[[ $ok -eq ${#summary_rows[@]} ]] && exit 0 || exit 1
