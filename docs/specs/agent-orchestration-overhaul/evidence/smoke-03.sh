#!/usr/bin/env bash
# Phase 03: the orchestration service in real processes, with a fake `claude`.
# Usage: AX_BIN_DIR=<dir with a slim ax> WORK=<empty scratch dir> bash smoke-03.sh
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
W=${WORK:?set WORK}; rm -rf "$W"; mkdir -p "$W/home" "$W/bin" "$W/proj"
export HOME="$W/home" AX_HOME_DIR="$W/home" AX_USAGE_DB="$W/home/usage.db" AX_TELEMETRY=0
cat > "$W/bin/claude" <<'SH'
#!/bin/sh
case "$*" in *slow*) echo started; sleep 34.444 & sleep 34.444; wait ;; *) echo "done: $*" | head -c 80; echo ;; esac
SH
chmod +x "$W/bin/claude"
export PATH="$W/bin:${AX_BIN_DIR:?}:$PATH"
cd "$W/proj" && git init -q && echo "fn main(){}" > main.rs && git add . && git -c user.email=a@b -c user.name=t commit -qm init
ax init . </dev/null >/dev/null 2>&1
step(){ echo; echo "=== $*"; }
runs(){ python3 -I -c "import sqlite3;c=sqlite3.connect('.ax/ax.db');print([r for r in c.execute('select substr(id,1,8),state,trigger_kind from orch_runs order by created_at')])"; }
lease(){ python3 -I -c "import sqlite3,time,json;c=sqlite3.connect('.ax/ax.db');r=c.execute('select owner,host,expires_at>?,fencing from orch_service_lease',(int(time.time()*1000),)).fetchone();print('lease', r)" 2>/dev/null || echo "lease none"; }
wait_for(){ for _ in $(seq 1 120); do eval "$1" >/dev/null 2>&1 && return 0; sleep 0.25; done; echo "TIMEOUT: $1"; return 1; }
KEY=e2e-admin-$(python3 -I -c "import uuid;print(uuid.uuid4())"); SHA=$(printf '%s' "$KEY" | sha256sum | cut -d' ' -f1)
cat > "$W/remote.json" <<JSON
{"public_url":"https://ax.example.test","oauth":{"built_in":true,"issuer":"https://ax.example.test/oauth","jwks_uri":"https://ax.example.test/oauth/jwks"},
 "projects":[{"id":"proj","root":"$W/proj","subjects":["owner"]}],
 "api_keys":[{"id":"admin","sha256":"$SHA","projects":["proj"],"write":true,"admin":true}]}
JSON

step "P1 the remote server starts with the module off: no service, no tables"
(ax mcp remote serve --config "$W/remote.json" --port 0 > "$W/remote.log" 2>&1) & REMOTE=$!
wait_for "grep -q local_url $W/remote.log"; sleep 2
python3 -I -c "import sqlite3;print('orch tables', sqlite3.connect('.ax/ax.db').execute(\"select count(*) from sqlite_master where name like 'orch_%' and type='table'\").fetchone()[0])"
step "P2 switched on in the settings: the service starts inside the server, no command needed"
ax settings set orchestration.enabled=true orchestration.defaultRuntime=claude orchestration.maxConcurrency=2 | tail -1
ax agent install code-reviewer >/dev/null; ax agent enable code-reviewer >/dev/null
python3 -I - <<'PY'
import json; p='.agents/x.json'
PY
# Allow the fake runtime to run this agent: everything it cannot enforce is granted.
ax agent export code-reviewer > "$W/agent.yaml"
python3 -I - "$W/agent.yaml" <<'PY'
import sys,yaml
p=sys.argv[1]; d=yaml.safe_load(open(p))
d['permissions']={'filesystem':'write','network':'any','gitCommit':True,'gitPush':True,'deploy':True}
yaml.safe_dump(d,open(p,'w'))
PY
ax agent update code-reviewer "$W/agent.yaml" >/dev/null 2>&1 || ax agent update "$W/agent.yaml" 2>&1 | tail -1
wait_for "python3 -I -c \"import sqlite3,time,sys;c=sqlite3.connect('.ax/ax.db');sys.exit(0 if c.execute('select expires_at>? from orch_service_lease',(int(time.time()*1000),)).fetchone()[0] else 1)\""
lease
ax worker status | tail -1
ax agent run code-reviewer --prompt hello --no-wait | tail -1
wait_for "python3 -I -c \"import sqlite3,sys;sys.exit(0 if sqlite3.connect('.ax/ax.db').execute(\\\"select count(*) from orch_runs where state='completed'\\\").fetchone()[0]>=1 else 1)\""
runs
step "P3 a second process (the diagnostic CLI mode) stands by; --once refuses next to the live service"
(timeout 6 ax schedule serve > "$W/cli.log" 2>&1); grep -m2 "service:" "$W/cli.log"
ax schedule serve --once 2>&1 | tail -1
step "P4 a long run does not hold up a second one"
ax agent run code-reviewer --prompt slow --no-wait | tail -1
sleep 1.5
ax agent run code-reviewer --prompt quick --no-wait | tail -1
wait_for "python3 -I -c \"import sqlite3,sys;sys.exit(0 if sqlite3.connect('.ax/ax.db').execute(\\\"select count(*) from orch_runs where state='completed'\\\").fetchone()[0]>=2 else 1)\""
runs
step "P5 SIGTERM to the server: the slow run gets its grace period, is cancelled, its tree stops, the lease is released"
kill -TERM $REMOTE; T0=$(date +%s.%N)
wait $REMOTE; echo "server exit=$? after $(python3 -I -c "print(round($(date +%s.%N)-$T0,1))") s"
runs; lease
pgrep -f "sleep 34.444" >/dev/null && echo "ORPHAN left" || echo "no agent process left"
step "P6 a crash (SIGKILL) during a run: the next service records unknown_outcome, stops the left-over tree, and does not run it again"
(ax mcp remote serve --config "$W/remote.json" --port 0 > "$W/remote2.log" 2>&1) & REMOTE=$!
ax agent run code-reviewer --prompt slow --no-wait | tail -1
wait_for "pgrep -f 'sleep 34.444'"
kill -KILL $REMOTE; wait $REMOTE 2>/dev/null
pgrep -f "sleep 34.444" >/dev/null && echo "after the crash the agent still runs (expected until recovery)"
# The killed server's own publication lease blocks a restart for a while
# (a check of `ax mcp remote serve`, not of orchestration): retry until it starts.
T0=$(date +%s)
for _ in $(seq 1 30); do
  (ax mcp remote serve --config "$W/remote.json" --port 0 > "$W/remote3.log" 2>&1) & REMOTE=$!
  sleep 3
  grep -q local_url "$W/remote3.log" && break
done
echo "restarted after $(( $(date +%s) - T0 )) s"
# Takeover: the old service lease and then the run's lease must expire (30 s each).
for _ in $(seq 1 120); do
  python3 -I -c "import sqlite3,sys;sys.exit(0 if sqlite3.connect('.ax/ax.db').execute(\"select count(*) from orch_runs where state='unknown_outcome'\").fetchone()[0]>=1 else 1)" && break
  sleep 1
done
echo "recovered $(( $(date +%s) - T0 )) s after the restart began"
sleep 1
runs
pgrep -f "sleep 34.444" >/dev/null && echo "ORPHAN left" || echo "the left-over tree was stopped"
step "P7 switched off in the settings: the service stops inside the running server"
ax settings set orchestration.enabled=false | tail -1
sleep 3; lease
ax worker status | tail -1
kill -TERM $REMOTE; wait $REMOTE; echo "server exit=$?"
