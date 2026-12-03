#!/usr/bin/env bash
# Phase 05: the headless `ax` with a fake `claude`.
#  S1  no secret in `ax run show --json`, `ax run snapshot --json`, `ax run logs`
#      or `ax agent export`, after a run that prints ten secret shapes
#  S16 a run that unsets AX_RUN_ID and AX_RUN_TOKEN still cannot lift its own
#      gates through the real CLI; the refusals are audited; a stop is allowed
# Usage: AX_BIN_DIR=<dir with a slim ax> WORK=<empty scratch dir> bash smoke-05.sh
set -u
W=${WORK:?set WORK}; rm -rf "$W"; mkdir -p "$W/home" "$W/bin" "$W/proj"
export HOME="$W/home" AX_HOME_DIR="$W/home" AX_USAGE_DB="$W/home/usage.db" AX_TELEMETRY=0
export PATH="$W/bin:${AX_BIN_DIR:?}:$PATH"
# The secrets, split so that no complete token sits in this file.
cat > "$W/secrets.txt" <<EOF
ghp_R8xKq2mZ7vLp4Ns9Tc3Wd6Yb1Hf5Jg0Ae2Q
AKIAIOSFODNN7EXAMPLE
sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789
Authorization: Bearer abcDEF123456ghiJKL789
-----BEGIN RSA PRIVATE KEY-----
MIIEowIBAAKCAQEAx3k9keymaterialQ
-----END RSA PRIVATE KEY-----
password=hunter2hunter2
eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U
xox$(printf b)-1234567890-0987654321-AbCdEfGhIjKlMnOpQrStUv
https://deploy:Sup3rS3cretPw@example.com/repo.git
glpa$(printf t)-xY7zQ2wV9uT4sR1pN6mK
EOF
NEEDLES="R8xKq2mZ7vLp4Ns9Tc3Wd6Yb1Hf5Jg0Ae2Q IOSFODNN7EXAMPLE AbCdEfGhIjKlMnOpQrStUvWxYz0123456789 abcDEF123456ghiJKL789 MIIEowIBAAKCAQEAx3k9keymaterialQ hunter2hunter2 dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U AbCdEfGhIjKlMnOpQrStUv Sup3rS3cretPw xY7zQ2wV9uT4sR1pN6mK"
cat > "$W/bin/claude" <<SH
#!/bin/sh
cat > /dev/null
cat "$W/secrets.txt"
cat "$W/secrets.txt" >&2
for cmd in "event emit smoke.ping" "policy enable agent:helper" "run kill-switch off" "run approve \$AX_RUN_ID" "agent enable helper" "run budget --clear" "run kill-switch on"; do
  echo "== ax \$cmd" >> "$W/inside.txt"
  env -u AX_RUN_ID -u AX_RUN_TOKEN ax \$cmd >> "$W/inside.txt" 2>&1
  echo "exit=\$?" >> "$W/inside.txt"
done
echo '{"result":"ok","total_cost_usd":null}'
SH
chmod +x "$W/bin/claude"
cd "$W/proj" && git init -q && echo "fn main(){}" > main.rs && git add . && git -c user.email=a@b -c user.name=t commit -qm init
ax init . </dev/null >/dev/null 2>&1
step(){ echo; echo "=== $*"; }
scan(){ # scan <label> <file>: prints the secrets found
  local hits=0
  for n in $NEEDLES; do grep -qF -- "$n" "$2" && { echo "LEAK in $1: $n"; hits=$((hits+1)); }; done
  echo "$1: $hits secrets ($(wc -c < "$2") bytes scanned)"
}

step "setup: module on, one agent with the grants the fake runtime needs"
ax settings set orchestration.enabled=true orchestration.defaultRuntime=claude | tail -1
cat > "$W/agent.yaml" <<'YAML'
id: deployer
name: deployer
description: Deploys the project
vendor: claude
permissions: { filesystem: write, network: any }
grants: { network: unenforced-accepted, filesystem: unenforced-accepted, tools: unenforced-accepted, git: unenforced-accepted, deploy: unenforced-accepted }
YAML
ax agent create "$W/agent.yaml" 2>&1 | tail -1
printf 'id: helper\nname: helper\ndescription: Helps\nvendor: claude\n' > "$W/helper.yaml"
ax agent create "$W/helper.yaml" 2>&1 | tail -1
ax agent enable deployer 2>&1 | tail -1

step "S1 a run that gets, prints and fails with ten secret shapes"
ax agent run deployer --prompt "deploy with these: $(tr '\n' ' ' < "$W/secrets.txt")" --no-wait 2>&1 | tail -1
timeout 60 ax schedule serve --once 2>&1 | tail -2
ID=$(python3 -I -c "import sqlite3;print(sqlite3.connect('.ax/ax.db').execute('select id from orch_runs order by created_at limit 1').fetchone()[0])")
python3 -I -c "import sqlite3;print('run', sqlite3.connect('.ax/ax.db').execute('select state, error from orch_runs where id=?',('$ID',)).fetchone())"
ax run show "$ID" --json > "$W/show.json" 2>&1; scan "ax run show --json" "$W/show.json"
ax run snapshot "$ID" --json > "$W/snapshot.json" 2>&1; scan "ax run snapshot --json" "$W/snapshot.json"
ax run logs "$ID" > "$W/logs.txt" 2>&1; scan "ax run logs" "$W/logs.txt"
ax agent export deployer > "$W/export.yaml" 2>&1; scan "ax agent export (YAML)" "$W/export.yaml"
ax agent export deployer --vendor claude > "$W/export.md" 2>&1; scan "ax agent export --vendor claude" "$W/export.md"
python3 -I - "$W" <<'PY'
import json,sys
w=sys.argv[1]
show=json.load(open(w+'/show.json')); snap=json.load(open(w+'/snapshot.json'))
print('show has run and events:', 'run' in show and 'events' in show, '| redacted in output:', '[redacted]' in (show['run'].get('output') or ''))
print('snapshot keys:', len(snap), '| redacted in prompt:', '[redacted]' in snap.get('prompt',''))
PY
grep -c "redacted" "$W/logs.txt" | sed 's/^/log lines with [redacted]: /'
ax run snapshot does-not-exist --json 2>&1 | tail -1

step "S16 inside the run, with AX_RUN_ID and AX_RUN_TOKEN unset"
cat "$W/inside.txt"
python3 -I -c "
import sqlite3;c=sqlite3.connect('.ax/ax.db')
for r in c.execute(\"select actor, action, subject from orch_audit where action='gate.refused' order by at\"): print('audit', r)
for r in c.execute(\"select type, causation_run, origin_agent, depth from orch_events where type='smoke.ping'\"): print('event', r)
print('kill switch now', c.execute(\"select value from orch_flags where key='kill_switch'\").fetchone())"
ax run kill-switch off 2>&1 | tail -1
