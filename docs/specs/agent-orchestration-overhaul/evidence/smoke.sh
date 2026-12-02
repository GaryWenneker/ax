#!/usr/bin/env bash
# Phase 01 live smoke. Usage: AX_BIN_DIR=<dir with ax> WORK=<empty scratch dir> bash smoke.sh
# Edits ~/.ax/config.json (orchestration.enabled). Run only on a throwaway HOME.
set -u
HERE=$(cd "$(dirname "$0")" && pwd); SP=${WORK:?set WORK}; mkdir -p $SP/fakebin; cp $HERE/fake-claude.sh $SP/fakebin/claude; chmod +x $SP/fakebin/claude
rm -rf $SP/proj; mkdir -p $SP/proj; (cd $SP/proj && git init -q && echo "fn main(){}" > main.rs && git add . && git -c user.email=a@b -c user.name=t commit -qm init && PATH=$AX_BIN_DIR:$PATH ax init . </dev/null >/dev/null 2>&1)
export PATH=$SP/fakebin:$AX_BIN_DIR:$PATH
cd $SP/proj
step(){ echo; echo "=== $*"; }
step "S1 list with orchestration off"; ax agent list --json 2>&1 | head -5
step "S2 global.db orch tables after list"; python3 -c "import sqlite3,os;c=sqlite3.connect(os.path.expanduser('~/.ax/global.db'));print(len([r for r in c.execute(\"select name from sqlite_master where name like 'orch_%' and type='table'\")]))"
step "S3 install template"; ax agent install code-reviewer 2>&1 | tail -3
step "S4 run while orchestration off"; ax agent run code-reviewer --prompt hi 2>&1 | tail -3; echo "exit=$?"
step "S5 enable orchestration (global config)"; python3 - <<'P'
import json,os;p=os.path.expanduser('~/.ax/config.json');d=json.load(open(p));d['orchestration']={'enabled':True};json.dump(d,open(p,'w'))
P
ax agent enable code-reviewer 2>&1 | tail -2
step "S6 run (restricted defaults)"; ax agent run code-reviewer --prompt hi 2>&1 | tail -4
step "S7 run --accept-unenforced"; ax agent run code-reviewer --prompt "hi" --accept-unenforced --json > run.json 2>&1; tail -c 1500 run.json; echo
step "S8 secrets in orch_runs.output/error and logs"; python3 - <<'P'
import sqlite3;c=sqlite3.connect('.ax/ax.db')
for r in c.execute("select id,state,substr(coalesce(output,''),1,200),substr(coalesce(error,''),1,200),cost_usd from orch_runs"): print(r)
print('logs with secret:',c.execute("select count(*) from orch_run_logs where line like '%ABCDEFGH12345SECRET%'").fetchone(), 'total logs', c.execute("select count(*) from orch_run_logs").fetchone())
print('output with secret:',c.execute("select count(*) from orch_runs where output like '%ABCDEFGH12345SECRET%' or error like '%ABCDEFGH12345SECRET%'").fetchone())
P
step "S9 policy agent runnable?"; mkdir -p .agents/agents; printf -- "---\nname: pol-agent\ndescription: a policy agent\n---\nDo things.\n" > .agents/agents/pol-agent.md; ax policy index >/dev/null 2>&1; python3 -c "import sqlite3;c=sqlite3.connect('.ax/ax.db');print('policy_agents rows',c.execute('select count(*) from policy_agents').fetchone())"; ax agent run pol-agent --prompt hi 2>&1 | tail -2
step "S10 schedule from template + serve --once"; ax agent install website-maintainer --with-schedule 2>&1 | tail -2; ax schedule list 2>&1 | head -5
step "S11 schedule trigger with orchestration OFF"; python3 - <<'P'
import json,os;p=os.path.expanduser('~/.ax/config.json');d=json.load(open(p));d['orchestration']={'enabled':False};json.dump(d,open(p,'w'))
P
SID=$(ax schedule list --json 2>/dev/null | python3 -c "import json,sys;d=json.load(sys.stdin);d=d if isinstance(d,list) else d.get('schedules',d);print(d[0]['id'])" 2>/dev/null); echo "schedule=$SID"; ax schedule trigger "$SID" 2>&1 | tail -2
python3 -c "import sqlite3;c=sqlite3.connect('.ax/ax.db');print([r for r in c.execute('select id,agent_id,state from orch_runs')])"
step "S12 serve --once with orchestration OFF"; timeout 20 ax schedule serve --once 2>&1 | tail -3; echo "exit=$?"
step "S13 kill switch + overview"; ax run --help 2>&1 | sed -n 1,30p
export PATH=$SP/fakebin:$AX_BIN_DIR:$PATH
cd $SP/proj
step(){ echo; echo "=== $*"; }
setorch(){ python3 -c "import json,os;p=os.path.expanduser('~/.ax/config.json');d=json.load(open(p));d['orchestration']={'enabled':$1};json.dump(d,open(p,'w'))"; }
setorch False
step "S4b exit code when orchestration off"; ax agent run code-reviewer --prompt hi >/dev/null 2>&1; echo "exit=$?"
setorch True
step "S6b run --vendor claude (restricted defaults)"; ax agent run code-reviewer --vendor claude --prompt hi 2>&1 | tail -4; 
step "S7b run --vendor claude --accept-unenforced"; python3 -I $HERE/meas.py ax agent run code-reviewer --vendor claude --prompt "hi" --accept-unenforced 2>&1 | tail -8
python3 - <<'P'
import sqlite3;c=sqlite3.connect('.ax/ax.db')
print([r[1] for r in c.execute("pragma table_info(orch_run_logs)")])
for r in c.execute("select id,state,vendor,substr(coalesce(output,''),1,160),substr(coalesce(error,''),1,160),cost_usd from orch_runs order by created_at"): print(r)
col=[r[1] for r in c.execute("pragma table_info(orch_run_logs)") if r[1] in ('text','line','content','message')][0]
print('log rows with raw secret:',c.execute(f"select count(*) from orch_run_logs where {col} like '%ABCDEFGH12345SECRET%'").fetchone(), 'total', c.execute("select count(*) from orch_run_logs").fetchone())
print('runs output/error with raw secret:',c.execute("select count(*) from orch_runs where output like '%ABCDEFGH12345SECRET%' or error like '%ABCDEFGH12345SECRET%'").fetchone())
print('snapshot has secret:',c.execute("select count(*) from orch_runs where snapshot like '%ABCDEFGH12345SECRET%'").fetchone())
P
step "S11b schedule trigger with orchestration OFF"; setorch False; ax schedule trigger website-maintainer-every-30-minutes 2>&1 | tail -2; echo "exit=$?"
python3 -c "import sqlite3;c=sqlite3.connect('.ax/ax.db');print([r for r in c.execute(\"select agent_id,state,trigger_kind from orch_runs where agent_id='website-maintainer'\")])" 2>&1 | tail -1
step "S12b serve --once with orchestration ON"; setorch True; python3 -I $HERE/meas.py timeout 60 ax schedule serve --once 2>&1 | tail -6
python3 -c "import sqlite3;c=sqlite3.connect('.ax/ax.db');print([r for r in c.execute('select agent_id,state from orch_runs order by created_at')])"
step "S13 kill switch on, then status"; ax run kill-switch on 2>&1|tail -1; ax run kill-switch status 2>&1|tail -1; ax agent run code-reviewer --vendor claude --prompt x --accept-unenforced 2>&1 | tail -1; ax run kill-switch off 2>&1|tail -1
step "S14 stuck preparing runs after S6 (no vendor)"; python3 -c "import sqlite3;c=sqlite3.connect('.ax/ax.db');print(c.execute(\"select count(*) from orch_runs where state='preparing'\").fetchone())"
step "S15 agent list overhead"; for i in 1 2 3; do python3 -I $HERE/meas.py ax agent list >/dev/null; done 2>&1 | grep MEAS; python3 -I $SP/meas.py ax agent list 2>/dev/null | grep MEAS
step "S11c schedule trigger with orchestration OFF and the agent enabled"; ax agent enable website-maintainer >/dev/null 2>&1; setorch False; ax schedule trigger website-maintainer-every-30-minutes; echo "exit=$?"
step "S16 wait for leases to expire, then serve --once recovers"; until python3 -c "
import sqlite3,time,sys;c=sqlite3.connect('.ax/ax.db');m=c.execute(\"select max(lease_expires_at) from orch_runs where state='preparing'\").fetchone()[0];sys.exit(0 if m is None or m < time.time()*1000-1000 else 1)"; do sleep 2; done
setorch True; timeout 120 ax schedule serve --once 2>&1 | tail -5
python3 -c "import sqlite3;c=sqlite3.connect('.ax/ax.db');print([r for r in c.execute('select agent_id,state,vendor from orch_runs order by created_at')])"
