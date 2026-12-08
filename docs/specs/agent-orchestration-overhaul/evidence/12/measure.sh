#!/usr/bin/env bash
# SPEC-12 V6 (AOO-12-06, slice 12-G): the phase 11 measurement driver
# (evidence/11/measure.sh) run again with the same profile, plus:
# - scheduler tick latency on the project store while `ax sync` writes it
#   (evidence/12/measure_tick_store.rs, copied into crates/ax-orchestrator/tests
#   for the run and removed again);
# - the host's orchestration RSS on `ax server run` (a local Primary config in
#   the scratch home, no peer), module off against on, 2 idle slots (Q12-11 (a)).
#
# Usage (from the repository root, after a slim debug build of ax):
#   WORK=<empty scratch dir> AX_BIN=target-dev/debug/ax TARGET_DIR=target-dev \
#     bash docs/specs/agent-orchestration-overhaul/evidence/12/measure.sh
#
# SRC: the source tree the orchestrator tests are built from (default: the
# repository). Point it at a `git archive` of the measured commit when the
# working tree has uncommitted changes; TARGET_DIR then names its own target.
#
# Optional: OUT (default: this folder's measurements.json), CONTENTION_SECS
# (default 120), TICK_SECS (default 120), SYNC_FILES (files changed before each
# `ax sync`, default 40), RSS_IDLE_SECS (default 20), RSS_RUNS (default 3).
#
# Deterministic and local: no network call is needed, no paid runtime runs
# (the agent run uses evidence/fake-claude.sh), and every store and setting
# lives under WORK (ax runs with HOME and AX_HOME_DIR in WORK/home). The
# measured repository is a copy of HEAD (`git archive`), indexed under WORK.
# Timing numbers vary from run to run; counts do not.
set -euo pipefail

REPO=$(git rev-parse --show-toplevel)
HERE="$REPO/docs/specs/agent-orchestration-overhaul/evidence"
WORK=${WORK:?set WORK to an empty scratch directory}
AX_BIN=$(cd "$(dirname "${AX_BIN:?set AX_BIN}")" && pwd)/$(basename "$AX_BIN")
TARGET_DIR=${TARGET_DIR:-target-dev}
SRC=${SRC:-$REPO}
OUT=${OUT:-$HERE/12/measurements.json}
CONTENTION_SECS=${CONTENTION_SECS:-120}
TICK_SECS=${TICK_SECS:-120}
RSS_IDLE_SECS=${RSS_IDLE_SECS:-20}
RSS_RUNS=${RSS_RUNS:-3}
SYNC_FILES=${SYNC_FILES:-40}
PROMPT="Audit the agent orchestration scheduler and worker lifecycle"

mkdir -p "$WORK"/{home,fakebin,raw}
# The tick-on-a-store test is not part of the crate: copied in for this run only.
TICK_TEST="$SRC/crates/ax-orchestrator/tests/measure_tick_store.rs"
[ -e "$TICK_TEST" ] && { echo "$TICK_TEST exists already; remove it first" >&2; exit 1; }
cp "$HERE/12/measure_tick_store.rs" "$TICK_TEST"
# The 1-minute load average every 5 s: other work on the machine shows here.
# Disowned, so that the plain `wait` calls below do not wait for it.
( while :; do echo "$(date +%s) $(cut -d' ' -f1 /proc/loadavg)" >> "$WORK/raw/loadavg.txt"; sleep 5; done ) &
LOAD_PID=$!
disown "$LOAD_PID"
trap 'rm -f "$TICK_TEST"; kill "$LOAD_PID" 2>/dev/null || true; pkill -f "$AX_BIN server run" 2>/dev/null || true' EXIT
cp "$HERE/fake-claude.sh" "$WORK/fakebin/claude"
chmod +x "$WORK/fakebin/claude"
H="$WORK/home"
PROJ="$WORK/proj"
RAW="$WORK/raw"

# ax with the throwaway home (cargo keeps the real HOME for its toolchain).
axh() { HOME="$H" AX_HOME_DIR="$H" PATH="$WORK/fakebin:$PATH" "$AX_BIN" "$@"; }
# One measured command: wall time, max RSS, CPU (evidence/meas.py).
meas() { HOME="$H" AX_HOME_DIR="$H" PATH="$WORK/fakebin:$PATH" python3 -I "$HERE/meas.py" "$@"; }
field() { grep -o "$1=[0-9.]*" | tail -1 | cut -d= -f2; }
setorch() {
  python3 -I - "$H/.ax/config.json" "$1" <<'P'
import json, os, sys
path, on = sys.argv[1], sys.argv[2] == "on"
os.makedirs(os.path.dirname(path), exist_ok=True)
data = json.load(open(path)) if os.path.exists(path) else {}
data.setdefault("orchestration", {})["enabled"] = on
data["orchestration"]["maxConcurrency"] = 2
json.dump(data, open(path, "w"))
P
}

echo "== machine and build"
COMMIT=$(git -C "$REPO" rev-parse --short HEAD)
DIRTY=$(git -C "$REPO" status --porcelain | wc -l)
CPUS=$(nproc)
MEM_GB=$(awk '/MemTotal/ {printf "%.0f", $2/1048576}' /proc/meminfo)
VERSION=$("$AX_BIN" version)

echo "== copy of HEAD and its index"
rm -rf "$PROJ"; mkdir -p "$PROJ"
git -C "$REPO" archive HEAD | tar -x -C "$PROJ"
(cd "$PROJ" && git init -q && git add -A && git -c user.email=m@example.invalid -c user.name=measure commit -qm snapshot)
setorch off
(cd "$PROJ" && meas "$AX_BIN" init . > "$RAW/init.txt" 2>&1) || true
INIT_WALL=$(field wall_s < "$RAW/init.txt"); INIT_RSS=$(field maxrss_mb < "$RAW/init.txt")
DB_MB=$(python3 -c "import os;print(round(os.path.getsize('$PROJ/.ax/ax.db')/1048576,1))")
GRAPH=$(python3 -I - "$PROJ/.ax/ax.db" <<'P'
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
def n(sql):
    try: return c.execute(sql).fetchone()[0]
    except Exception: return None
print(f"{n('select count(*) from nodes')} {n('select count(*) from edges')}")
P
)

echo "== disabled: preflight with the module off (5 runs)"
: > "$RAW/preflight.txt"
for n in 1 2 3 4 5; do
  (cd "$PROJ" && meas "$AX_BIN" preflight --prompt "$PROMPT" --json > "$RAW/preflight-$n.txt" 2>&1) || true
  grep "##MEAS" "$RAW/preflight-$n.txt" >> "$RAW/preflight.txt"
done
PF_BYTES=$(cd "$PROJ" && axh preflight --prompt "$PROMPT" --json 2>/dev/null | wc -c)
ORCH_TABLES_OFF=$(python3 -I - "$PROJ/.ax/ax.db" "$H/.ax/global.db" <<'P'
import sqlite3, sys, os
total = 0
for path in sys.argv[1:]:
    if os.path.exists(path):
        c = sqlite3.connect(path)
        total += c.execute("select count(*) from sqlite_master where type='table' and name like 'orch_%'").fetchone()[0]
print(total)
P
)

echo "== concurrent preflights (4 at once, 3 rounds)"
: > "$RAW/concurrent.txt"
for round in 1 2 3; do
  for n in 1 2 3 4; do
    (cd "$PROJ" && meas "$AX_BIN" preflight --prompt "$PROMPT" --json > "$RAW/conc-$round-$n.txt" 2>&1) &
  done
  wait
  for n in 1 2 3 4; do grep "##MEAS" "$RAW/conc-$round-$n.txt" >> "$RAW/concurrent.txt"; done
done

echo "== 1 agent"
setorch on
echo "== preflight with the module on (5 runs)"
: > "$RAW/preflight-on.txt"
for n in 1 2 3 4 5; do
  (cd "$PROJ" && meas "$AX_BIN" preflight --prompt "$PROMPT" --json > "$RAW/preflight-on-$n.txt" 2>&1) || true
  grep "##MEAS" "$RAW/preflight-on-$n.txt" >> "$RAW/preflight-on.txt"
done
ORCH_TABLES_ON=$(python3 -I - "$PROJ/.ax/ax.db" "$H/.ax/global.db" <<'P2'
import sqlite3, sys, os
total = 0
for path in sys.argv[1:]:
    if os.path.exists(path):
        c = sqlite3.connect(path)
        total += c.execute("select count(*) from sqlite_master where type='table' and name like 'orch_%'").fetchone()[0]
print(total)
P2
)
(cd "$PROJ" && axh agent install code-reviewer > "$RAW/install.txt" 2>&1 && axh agent enable code-reviewer >> "$RAW/install.txt" 2>&1) || true
(cd "$PROJ" && meas "$AX_BIN" agent list > "$RAW/list-1.txt" 2>&1) || true
(cd "$PROJ" && meas "$AX_BIN" agent run code-reviewer --vendor claude --prompt hi --accept-unenforced > "$RAW/run-1.txt" 2>&1) || true
(cd "$PROJ" && meas "$AX_BIN" schedule serve --once > "$RAW/serve-once.txt" 2>&1) || true

echo "== a small project, as the AUDIT section 5 baseline measured it (1 file, 1 agent)"
SMALL="$WORK/small"
rm -rf "$SMALL"; mkdir -p "$SMALL"
(cd "$SMALL" && git init -q && echo "fn main(){}" > main.rs && git add . \
  && git -c user.email=m@example.invalid -c user.name=measure commit -qm init && axh init . < /dev/null > /dev/null 2>&1)
(cd "$SMALL" && axh agent install code-reviewer > /dev/null 2>&1 && axh agent enable code-reviewer > /dev/null 2>&1) || true
: > "$RAW/small-list.txt"; : > "$RAW/small-run.txt"; : > "$RAW/small-serve.txt"
for n in 1 2 3; do
  (cd "$SMALL" && meas "$AX_BIN" agent list > "$RAW/small-list-$n.txt" 2>&1) || true
  grep "##MEAS" "$RAW/small-list-$n.txt" >> "$RAW/small-list.txt"
  (cd "$SMALL" && meas "$AX_BIN" agent run code-reviewer --vendor claude --prompt hi --accept-unenforced > "$RAW/small-run-$n.txt" 2>&1) || true
  grep "##MEAS" "$RAW/small-run-$n.txt" >> "$RAW/small-run.txt"
  (cd "$SMALL" && meas "$AX_BIN" schedule serve --once > "$RAW/small-serve-$n.txt" 2>&1) || true
  grep "##MEAS" "$RAW/small-serve-$n.txt" >> "$RAW/small-serve.txt"
done
# strace -f follows the forked ax; timeout stops strace, which ends ax with it.
(cd "$SMALL" && HOME="$H" AX_HOME_DIR="$H" timeout -s INT 30 strace -f -c -e trace=pwrite64,pread64,fsync,fdatasync \
  -o "$RAW/small-idle-strace.txt" "$AX_BIN" schedule serve --every 5 > "$RAW/small-idle-serve.txt" 2>&1) || true
pkill -f "$AX_BIN schedule serve" 2> /dev/null || true

echo "== N agents (100 more)"
for n in $(seq -w 1 100); do
  printf '{"id":"bulk-%s","name":"bulk %s","vendor":"claude","description":"measure"}' "$n" "$n" \
    | (cd "$PROJ" && axh agent create - > /dev/null 2>> "$RAW/bulk-errors.txt") || true
done
AGENTS=$(cd "$PROJ" && axh agent list --json 2>/dev/null | python3 -I -c "import json,sys;d=json.load(sys.stdin);d=d if isinstance(d,list) else d.get('agents',[]);print(len(d))" || echo 0)
: > "$RAW/list-n.txt"
for n in 1 2 3 4 5; do
  (cd "$PROJ" && meas "$AX_BIN" agent list > "$RAW/list-n-$n.txt" 2>&1) || true
  grep "##MEAS" "$RAW/list-n-$n.txt" >> "$RAW/list-n.txt"
done

echo "== idle: ax schedule serve for 30 s (system calls)"
(cd "$PROJ" && HOME="$H" AX_HOME_DIR="$H" timeout -s INT 30 strace -f -c -e trace=pwrite64,pread64,fsync,fdatasync \
  -o "$RAW/idle-strace.txt" "$AX_BIN" schedule serve --every 5 > "$RAW/idle-serve.txt" 2>&1) || true
pkill -f "$AX_BIN schedule serve" 2> /dev/null || true
setorch off

echo "== host RSS: ax server run (local Primary, no peer), module off against on, 2 idle slots"
SRV="$WORK/server"
rm -rf "$SRV"; mkdir -p "$SRV"
axh server init --config "$SRV/server.json" --role primary --cluster measure --project small --path "$SMALL" > "$RAW/server-init.txt" 2>&1
TOKEN=$(python3 -I -c "import secrets;print(secrets.token_hex(24))")
: > "$RAW/server-rss.txt"
for n in $(seq 1 "$RSS_RUNS"); do
  for mode in off on; do
    setorch "$mode"
    HOME="$H" AX_HOME_DIR="$H" AX_SERVER_SMALL_TOKEN="$TOKEN" "$AX_BIN" server run --config "$SRV/server.json" \
      --bind 127.0.0.1:9170 --push-port 0 > "$RAW/server-$mode-$n.log" 2>&1 &
    pid=$!
    sleep "$RSS_IDLE_SECS"
    if kill -0 "$pid" 2>/dev/null; then
      rss=$(awk '/^VmRSS/ {print $2}' "/proc/$pid/status"); hwm=$(awk '/^VmHWM/ {print $2}' "/proc/$pid/status")
      echo "mode=$mode run=$n vmrss_kb=$rss vmhwm_kb=$hwm" >> "$RAW/server-rss.txt"
      kill -TERM "$pid"; wait "$pid" 2>/dev/null || true
    else
      wait "$pid" 2>/dev/null || true
      echo "mode=$mode run=$n exited" >> "$RAW/server-rss.txt"
    fi
  done
done
setorch off

echo "== contention: two busy slots, without and beside ax sync"
cd "$SRC"
CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 AX_SKIP_WEB_BUILD=1 \
  cargo test -q -p ax-orchestrator --test measure --test measure_tick_store --target-dir "$TARGET_DIR" --no-run 2> "$RAW/cargo-build.txt"
run_contention() {
  AX_MEASURE_DB="$PROJ/.ax/ax.db" AX_MEASURE_SECS="$CONTENTION_SECS" AX_MEASURE_LABEL="$1" \
  AX_MEASURE_OUT="$RAW/contention-$1.json" CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 \
  AX_SKIP_WEB_BUILD=1 cargo test -q -p ax-orchestrator --test measure --target-dir "$TARGET_DIR" \
    -- --ignored --exact measure_contention > "$RAW/contention-$1.log" 2>&1
}
run_contention alone
# `ax sync` writes the same store in a loop: each pass changes SYNC_FILES
# source files (an appended comment line) and syncs.
: > "$RAW/sync.txt"
STOP="$WORK/stop-sync"; rm -f "$STOP"
(
  pass=0
  mapfile -t FILES < <(cd "$PROJ" && git ls-files 'crates/*.rs' | head -n "$SYNC_FILES")
  while [ ! -e "$STOP" ]; do
    pass=$((pass + 1))
    for f in "${FILES[@]}"; do printf '// measure pass %s\n' "$pass" >> "$PROJ/$f"; done
    t0=$(date +%s.%N)
    (cd "$PROJ" && meas "$AX_BIN" sync > "$RAW/sync-$pass.txt" 2>&1) || true
    grep "##MEAS" "$RAW/sync-$pass.txt" >> "$RAW/sync.txt" || true
    echo "$pass $t0 $(date +%s.%N)" >> "$RAW/sync-times.txt"
  done
) &
SYNC_PID=$!
sleep 5
date +%s.%N > "$RAW/window-contention-start"
run_contention beside-sync
date +%s.%N > "$RAW/window-contention-end"

echo "== tick latency on the same store, beside the same ax sync loop"
# The service lease of the contention run (30 s) has to expire first; the
# test waits for its two runs to start and records how long that took.
date +%s.%N > "$RAW/window-tick-start"
AX_MEASURE_PROJECT="$PROJ" AX_MEASURE_SECS="$TICK_SECS" AX_MEASURE_OUT="$RAW/tick-beside-sync.json" \
  CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 AX_SKIP_WEB_BUILD=1 \
  cargo test -q -p ax-orchestrator --test measure_tick_store --target-dir "$TARGET_DIR" \
  -- --ignored --exact measure_tick_latency_on_store > "$RAW/tick-beside-sync.log" 2>&1 || true
date +%s.%N > "$RAW/window-tick-end"
touch "$STOP"; wait "$SYNC_PID" || true
echo "== tick latency alone (a new store, as phase 11 measured it)"
AX_MEASURE_SECS=30 AX_MEASURE_OUT="$RAW/tick-alone.json" CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 AX_SKIP_WEB_BUILD=1 \
  cargo test -q -p ax-orchestrator --test measure --target-dir "$TARGET_DIR" \
  -- --ignored --exact measure_tick_latency > "$RAW/tick-alone.log" 2>&1 || true

echo "== large history and event volume"
AX_MEASURE_OUT="$RAW/history.json" CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 AX_SKIP_WEB_BUILD=1 \
  cargo test -q -p ax-orchestrator --test measure --target-dir "$TARGET_DIR" \
  -- --ignored --exact measure_history_and_events > "$RAW/history.log" 2>&1

echo "== write $OUT"
python3 -I - "$RAW" "$OUT" <<P
import json, os, re, statistics, sys
raw, out = sys.argv[1], sys.argv[2]
def meas_lines(name):
    rows = []
    for line in open(os.path.join(raw, name)):
        m = dict(re.findall(r"(\w+)=([-0-9.]+)", line))
        if m: rows.append({k: float(v) for k, v in m.items()})
    return rows
def one(name):
    rows = meas_lines(name)
    return rows[-1] if rows else None
def walls(name):
    rows = meas_lines(name)
    w = sorted(r["wall_s"] for r in rows)
    return {"runs": len(w), "wallS": w, "medianS": statistics.median(w) if w else None,
            "maxRssMb": max((r["maxrss_mb"] for r in rows), default=None),
            "exitCodes": sorted({int(r["exit"]) for r in rows})}
def strace(name):
    calls = {}
    path = os.path.join(raw, name)
    if os.path.exists(path):
        for line in open(path):
            parts = line.split()
            if len(parts) >= 4 and parts[-1] in ("pwrite64", "pread64", "fsync", "fdatasync"):
                calls[parts[-1]] = int(parts[3])
    return calls
def window(name):
    try:
        return (float(open(os.path.join(raw, f"window-{name}-start")).read()),
                float(open(os.path.join(raw, f"window-{name}-end")).read()))
    except OSError:
        return None
def in_window(name):
    w = window(name)
    path = os.path.join(raw, "sync-times.txt")
    if w is None or not os.path.exists(path):
        return None
    passes = []
    for line in open(path):
        n, a, b = line.split()
        a, b = float(a), float(b)
        if b > w[0] and a < w[1]:
            text = open(os.path.join(raw, f"sync-{n}.txt")).read()
            m = re.search(r"exit=(-?\d+) wall_s=([0-9.]+)", text)
            passes.append({"pass": int(n), "wallS": float(m.group(2)) if m else None,
                           "exit": int(m.group(1)) if m else None,
                           "indexBusy": "The index is busy" in text})
    return {"windowS": round(w[1] - w[0], 1), "passes": passes}
def load_average():
    vals = [float(l.split()[1]) for l in open(os.path.join(raw, "loadavg.txt")) if len(l.split()) == 2]
    return {"samples": len(vals), "median": statistics.median(vals) if vals else None,
            "max": max(vals, default=None), "note": "1-minute load average every 5 s over the whole run; 4 vCPU"}
def server_rss():
    rows = []
    for line in open(os.path.join(raw, "server-rss.txt")):
        rows.append(dict(kv.split("=") for kv in line.split()))
    def col(mode, key):
        return [int(r[key]) for r in rows if r.get("mode") == mode and key in r]
    out = {"host": "ax server run --config <local Primary> --push-port 0, no peer",
           "rows": rows}
    for key in ("vmrss_kb", "vmhwm_kb"):
        off, on = col("off", key), col("on", key)
        if off and on:
            out[key + "MedianDiffMb"] = round((statistics.median(on) - statistics.median(off)) / 1024, 1)
    return out
def load(name):
    path = os.path.join(raw, name)
    return json.load(open(path)) if os.path.exists(path) else None
result = {
  "machine": {"os": "Linux", "kind": "cloud container", "cpus": $CPUS, "memoryGb": $MEM_GB},
  "build": {"commit": "$COMMIT", "uncommittedFiles": $DIRTY, "binary": "$VERSION",
            "profile": "dev (debug, unoptimized), slim features: minimal-grammars mimalloc replication orchestration"},
  "index": {"init": one("init.txt"), "storeMb": $DB_MB, "nodesEdges": "$GRAPH"},
  "disabled": {"preflight": walls("preflight.txt"), "jsonBytes": $PF_BYTES,
               "orchTablesAfterPreflight": $ORCH_TABLES_OFF},
  "enabled": {"preflight": walls("preflight-on.txt"),
              "orchTablesBeforeAnyOrchestrationCall": $ORCH_TABLES_ON},
  "concurrentPreflights": dict(walls("concurrent.txt"), parallel=4),
  "oneAgent": {"agentList": one("list-1.txt"), "agentRun": one("run-1.txt"),
               "serveOnce": one("serve-once.txt")},
  "smallProject": {"agentList": walls("small-list.txt"), "agentRun": walls("small-run.txt"),
                   "serveOnce": walls("small-serve.txt"),
                   "idle": {"seconds": 30, "syscalls": strace("small-idle-strace.txt")}},
  "nAgents": {"agents": $AGENTS, "agentList": walls("list-n.txt")},
  "idle": {"seconds": 30, "syscalls": strace("idle-strace.txt")},
  "contention": {"alone": load("contention-alone.json"),
                 "besideSync": load("contention-beside-sync.json"),
                 "syncPasses": walls("sync.txt"), "syncFilesChangedPerPass": $SYNC_FILES,
                 "syncRefusedIndexBusy": sum(1 for f in os.listdir(raw) if f.startswith("sync-")
                     and "The index is busy" in open(os.path.join(raw, f)).read())},
  "historyAndEvents": load("history.json"),
  "tick": {"alone": load("tick-alone.json"), "besideSync": load("tick-beside-sync.json"),
           "syncPassesInWindow": in_window("tick")},
  "serverRss": server_rss(),
  "loadAverage1m": load_average(),
}
result["contention"]["syncPassesInWindow"] = in_window("contention")
json.dump(result, open(out, "w"), indent=2, sort_keys=True)
open(out, "a").write("\n")
print(json.dumps(result["contention"], indent=1)[:2000])
P
echo "done: $OUT"
