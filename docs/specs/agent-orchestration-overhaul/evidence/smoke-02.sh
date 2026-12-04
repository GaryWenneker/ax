#!/usr/bin/env bash
# Phase 02 CLI check: the optional module end to end with a fake `claude`.
# Usage: AX_BIN_DIR=<dir with a slim ax> WORK=<empty scratch dir> bash smoke-02.sh
# Everything runs in WORK: HOME and AX_HOME_DIR point there, nothing else is touched.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
W=${WORK:?set WORK}; rm -rf "$W"; mkdir -p "$W/home" "$W/bin" "$W/proj"
export HOME="$W/home" AX_HOME_DIR="$W/home" AX_USAGE_DB="$W/home/usage.db" AX_TELEMETRY=0
cp "$HERE/fake-claude.sh" "$W/bin/claude"; printf '#!/bin/sh\necho started; sleep 30\n' > "$W/bin/slow-claude"; chmod +x "$W/bin/"*
export PATH="$W/bin:${AX_BIN_DIR:?}:$PATH"
cd "$W/proj" && git init -q && echo "fn main(){}" > main.rs && git add . && git -c user.email=a@b -c user.name=t commit -qm init
ax init . </dev/null >/dev/null 2>&1
step(){ echo; echo "=== $*"; }
tables(){ python3 -I -c "import sqlite3,sys;print(sys.argv[1].split('/')[-1], sqlite3.connect(sys.argv[1]).execute(\"select count(*) from sqlite_master where type='table' and name like 'orch_%'\").fetchone()[0])" "$1"; }
runs(){ python3 -I -c "import sqlite3;c=sqlite3.connect('.ax/ax.db');print([r for r in c.execute('select agent_id,state,vendor from orch_runs order by created_at')])"; }

step "P1 a fresh install: the module is off and nothing is created"
ax settings get | grep -E "^orchestration|Agent orchestration is"
ax agent list; echo "exit=$?"
tables .ax/ax.db; tables "$HOME/.ax/global.db"
step "P2 off: starting work is refused"
ax agent install code-reviewer; echo "exit=$?"
ax agent run code-reviewer --prompt hi; echo "exit=$?"
ax schedule trigger any; echo "exit=$?"
ax run retry any; echo "exit=$?"
ax event emit spec.updated; echo "exit=$?"
tables .ax/ax.db
step "P3 a bad value is named and nothing is saved"
ax settings set orchestration.enabled=true orchestration.maxConcurrency=0; echo "exit=$?"
test -f "$HOME/.ax/config.json" && cat "$HOME/.ax/config.json" || echo "no machine config written"
step "P4 switched on with a default runtime: a run of an agent without a vendor uses it"
ax settings set orchestration.enabled=true orchestration.defaultRuntime=claude orchestration.maxConcurrency=2
python3 -I -c "import json,os;print(json.load(open(os.path.expanduser('~/.ax/config.json')))['orchestration'])"
ax agent install code-reviewer >/dev/null && ax agent enable code-reviewer >/dev/null
ax agent run code-reviewer --prompt hi --accept-unenforced | head -2
runs
step "P5 the project switches it off for itself; the machine stays on"
ax settings set orchestration.project.enabled=false | tail -1
cat ax.json
ax agent run code-reviewer --prompt hi --accept-unenforced; echo "exit=$?"
ax run list | head -3; echo "reading still works: exit=$?"
ax settings set orchestration.project.enabled=true | tail -1
step "P6 switching off while the scheduler runs: the running run stops, the scheduler exits, nothing is deleted"
cp "$W/bin/slow-claude" "$W/bin/claude"
ax agent run code-reviewer --prompt slow --accept-unenforced --no-wait
(ax schedule serve --every 1 > "$W/serve.log" 2>&1; echo "serve exit=$?" >> "$W/serve.log") &
for _ in $(seq 1 60); do runs | grep -q "'running'" && break; sleep 0.5; done; runs
before=$(python3 -I -c "import sqlite3;print(sqlite3.connect('.ax/ax.db').execute('select count(*) from orch_runs').fetchone()[0])")
ax settings set orchestration.enabled=false | tail -1
for _ in $(seq 1 40); do grep -q "serve exit" "$W/serve.log" && break; sleep 0.5; done
cat "$W/serve.log"; runs
after=$(python3 -I -c "import sqlite3;print(sqlite3.connect('.ax/ax.db').execute('select count(*) from orch_runs').fetchone()[0])")
echo "run rows before=$before after=$after"
pgrep -f "sleep 30" >/dev/null && echo "ORPHAN: the agent process still runs" || echo "no agent process left"
step "P7 a run queued before the module was switched on again does not start"
ax settings set orchestration.enabled=true | tail -1
python3 -I - <<'PY'
import sqlite3; c=sqlite3.connect('.ax/ax.db')
# A run that was queued while the module was on, before the switch.
c.execute("UPDATE orch_runs SET state='queued', created_at=created_at-100000 WHERE rowid=(SELECT max(rowid) FROM orch_runs)"); c.commit()
PY
cp "$HERE/fake-claude.sh" "$W/bin/claude"
ax schedule serve --once | tail -3
runs
python3 -I -c "import sqlite3;c=sqlite3.connect('.ax/ax.db');print(c.execute('select to_state, message from orch_run_events order by at desc, seq desc limit 1').fetchone())"
step "P8 an agent run cannot change the module"
AX_RUN_ID=x ax settings set orchestration.enabled=false; echo "exit=$?"
ax settings get | grep "Agent orchestration is"
