#!/usr/bin/env bash
# End-to-end run of the offline protocol on a built headless ax
# (docs/specs/resilient-memory, F.8 and I.8): the CLI, a file-only agent,
# an MCP stdio session and an upload to `ax mcp remote serve`.
#   tools/offline-e2e.sh AX_BINARY
# Everything happens in a temp directory with its own HOME and usage database.
set -uo pipefail
AX="$1"
WORK="$(mktemp -d "${TMPDIR:-/tmp}/ax-offline-e2e.XXXXXX")"; WORK="$(cd "$WORK" && pwd -P)"
PIDS=()
cleanup() { for p in "${PIDS[@]:-}"; do [[ -n "$p" ]] && kill "$p" 2>/dev/null; done; wait 2>/dev/null; rm -rf "$WORK"; }
trap cleanup EXIT
export HOME="$WORK/home" AX_USAGE_DB="$WORK/home/usage.db" AX_TELEMETRY=0
unset AX_MCP_TOOLS
mkdir -p "$HOME"
PASS=0; FAIL=0
check() { # name condition-output
  if [[ "$2" == ok ]]; then echo "PASS $1"; PASS=$((PASS+1)); else echo "FAIL $1: $2"; FAIL=$((FAIL+1)); fi
}
jget() { python3 -c "import json,sys; d=json.load(sys.stdin); print(eval('d'+sys.argv[1]))" "$1"; }
uuid() { uuidgen | tr 'A-Z' 'a-z'; }

init_project() { # dir
  mkdir -p "$1"; printf 'pub fn f() -> u32 { 1 }\n' > "$1/lib.rs"
  (cd "$1" && "$AX" init . </dev/null >/dev/null 2>&1 && "$AX" index . </dev/null >/dev/null 2>&1)
}
# A file-only agent: event first, ready marker second (marker publication).
publish() { # dir project type payload-json [extra-json]
  local id; id="$(uuid)"
  python3 - "$1" "$id" "$2" "$3" "$4" "${5:-{\}}" <<'PY'
import json, sys, datetime
d, eid, project, kind, payload, extra = sys.argv[1:]
ev = {"protocol": "ax.offline", "schema_version": 1, "event_id": eid, "event_type": kind,
      "publication": "marker", "created_at": datetime.datetime.now(datetime.UTC).strftime("%Y-%m-%dT%H:%M:%SZ"),
      "project_id": project, "stream_id": "offline:e2e-" + eid[:8], "sequence": 0,
      "source": {"agent": "e2e-agent"}, "payload": json.loads(payload)}
ev.update(json.loads(extra))
pending = f"{d}/.ax/offline/pending"
open(f"{pending}/{eid}.json", "w").write(json.dumps(ev, indent=2))
open(f"{pending}/{eid}.ready.json", "w").write(json.dumps({"protocol": "ax.offline.ready", "schema_version": 1, "event_id": eid}))
PY
  echo "$id"
}

# ---------- 1. Local: CLI, file-only agent, preflight ----------
P="$WORK/local"; init_project "$P"; cd "$P"
"$AX" preflight --prompt "start" </dev/null >/dev/null 2>&1
[[ -f .ax/offline/manifest.json && -f .ax/offline/protocol.md ]] && check "preflight creates the spool and protocol.md" ok || check "preflight creates the spool" "missing"
PROJECT="$(jget '["project_id"]' < .ax/offline/manifest.json)"
DEC="$(publish "$P" "$PROJECT" decision.recorded '{"title":"E2E offline decision","body":"Written by a file-only agent, marker-e2e-41."}' '{"session_id":"offline:sess-e2e","references":{"plan_id":"plan-e2e","step_id":"I.8"}}')"
SECRET="ghp_abcdefghijklmnopqrstuvwxyz0123456789"
CRED="$(publish "$P" "$PROJECT" decision.recorded "{\"body\":\"token $SECRET\"}")"
DEL="$(publish "$P" "$PROJECT" memory.deleted '{"memory_id":"no-such-memory"}')"
FOREIGN="$(publish "$P" "someone-else" decision.recorded '{"body":"not ours"}')"

out="$("$AX" offline validate --json 2>&1)"; echo "$out" | grep -q '"checked"' && check "offline validate" ok || check "offline validate" "$out"
out="$("$AX" offline status --json 2>&1)"
[[ "$(echo "$out" | jget '["status"]["pending"]')" == 4 ]] && check "status counts 4 pending" ok || check "status pending" "$out"

out="$("$AX" preflight --prompt "continue" </dev/null 2>&1)"
echo "$out" | grep -qi offline && check "preflight reports the offline import" ok || check "preflight offline report" "${out:0:300}"
"$AX" offline sync --json >/dev/null 2>&1
out="$("$AX" offline status --json 2>&1)"
s="$(echo "$out" | jget '["status"]')"
python3 - "$s" <<'PY' && check "after sync: 1 synced, 2 rejected, 1 conflict, 0 pending" ok || check "after sync" "$s"
import ast, sys; s = ast.literal_eval(sys.argv[1])
sys.exit(0 if (s["pending"], s["synced"], s["rejected"], s["conflicts"]) == (0, 1, 2, 1) else 1)
PY
out="$("$AX" recall "marker-e2e-41" 2>&1)"; echo "$out" | grep -q "E2E offline decision" && check "the decision is a memory (ax recall)" ok || check "recall" "${out:0:300}"
out="$("$AX" offline inspect "$CRED" --json 2>&1)"
echo "$out" | grep -q credential_detected && ! echo "$out" | grep -q "$SECRET" && check "inspect shows credential_detected, never the secret" ok || check "inspect credential" "${out:0:300}"
grep -rqF "$SECRET" .ax/offline/receipts .ax/offline/sync-state.json 2>/dev/null && check "secret absent from receipts and metrics" "found" || check "secret absent from receipts and metrics" ok
out="$("$AX" offline inspect "$FOREIGN" --json 2>&1)"; echo "$out" | grep -q invalid_project && check "foreign project rejected" ok || check "foreign" "${out:0:300}"
out="$("$AX" offline conflicts --json 2>&1)"; echo "$out" | grep -q "$DEL" && check "the delete waits in conflicts" ok || check "conflicts" "${out:0:300}"
out="$("$AX" offline resolve "$DEL" --apply 2>&1)"; [[ $? -ne 0 ]] && check "apply without --yes is refused" ok || check "apply without --yes" "${out:0:300}"
out="$("$AX" offline resolve "$DEL" --dismiss --note "e2e: never existed" --json 2>&1)"
grep -q "e2e: never existed" .ax/offline/resolutions.jsonl 2>/dev/null && check "dismiss recorded in the audit trail" ok || check "dismiss" "${out:0:300}"
out="$("$AX" offline list synced --session offline:sess-e2e --json 2>&1)"; echo "$out" | grep -q "$DEC" && check "list filter by session" ok || check "list filter" "${out:0:300}"
out="$("$AX" offline doctor --json 2>&1)"; echo "$out" | grep -q findings && check "doctor" ok || check "doctor" "${out:0:300}"
"$AX" offline config --set retention_days=60 >/dev/null 2>&1
[[ "$(jget '["offline"]["retention_days"]' < ax.json 2>/dev/null)" == 60 ]] && check "config --set writes ax.json" ok || check "config --set" "$(cat ax.json 2>/dev/null | head -c 300)"
out="$("$AX" offline config --set retention_days=99999 2>&1)"; [[ $? -ne 0 ]] && check "config refuses an out-of-range value" ok || check "config range" "$out"
"$AX" offline sync --json >/dev/null 2>&1
n="$(sqlite3 .ax/ax.db "SELECT COUNT(*) FROM memories WHERE source='offline'" 2>/dev/null)"
[[ "$n" == 1 ]] && check "a second sync imports nothing twice" ok || check "idempotent" "count=$n"

# ---------- 2. MCP stdio session ----------
MCP_OUT="$(python3 - "$AX" "$P" <<'PY'
import json, subprocess, sys, os
ax, root = sys.argv[1:]
env = dict(os.environ, AX_MCP_TOOLS="offline")
p = subprocess.Popen([ax, "serve", "--mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env, cwd=root, text=True)
def send(msg):
    p.stdin.write(json.dumps(msg) + "\n"); p.stdin.flush()
def recv(want):
    while True:
        line = p.stdout.readline()
        if not line: return None
        try: m = json.loads(line)
        except Exception: continue
        if m.get("id") == want: return m
send({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "e2e", "version": "1"}}})
recv(1)
send({"jsonrpc": "2.0", "method": "notifications/initialized"})
send({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})
tools = [t["name"] for t in (recv(2) or {}).get("result", {}).get("tools", [])]
send({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "ax_offline", "arguments": {"action": "status"}}})
st = recv(3)
send({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "ax_offline", "arguments": {"action": "resolve", "eventId": "x", "resolution": "apply"}}})
ap = recv(4)
p.kill()
print(json.dumps({"has_tool": "ax_offline" in tools, "status": json.dumps(st)[:400], "apply": json.dumps(ap)[:400]}))
PY
)"
echo "$MCP_OUT" | grep -q '"has_tool": true' && check "MCP lists ax_offline with AX_MCP_TOOLS=offline" ok || check "MCP tool list" "${MCP_OUT:0:400}"
echo "$MCP_OUT" | grep -q 'databaseProject' && check "MCP ax_offline status answers" ok || check "MCP status" "${MCP_OUT:0:400}"
echo "$MCP_OUT" | python3 -c "import json,sys; a=json.load(sys.stdin)['apply']; sys.exit(0 if ('needs a person' in a) else 1)" && check "MCP refuses apply (needs a person)" ok || check "MCP apply" "${MCP_OUT:0:400}"

# ---------- 3. Remote upload against ax mcp remote serve ----------
S="$WORK/server"; init_project "$S"
# The client is a folder where a file-only agent worked: no local ax database.
C="$WORK/client"; mkdir -p "$C/.ax/offline/pending"
WRITE_KEY="e2e-write-$(uuid)"; READ_KEY="e2e-read-$(uuid)"
sha() { printf '%s' "$1" | shasum -a 256 | cut -d' ' -f1; }
cat > "$WORK/remote.json" <<JSON
{"public_url": "https://ax.example.test",
 "oauth": {"built_in": true, "issuer": "https://ax.example.test/oauth", "jwks_uri": "https://ax.example.test/oauth/jwks"},
 "projects": [{"id": "srv", "root": "$S", "subjects": ["owner"]}],
 "api_keys": [{"id": "writer", "sha256": "$(sha "$WRITE_KEY")", "projects": ["srv"], "write": true},
              {"id": "reader", "sha256": "$(sha "$READ_KEY")", "projects": ["srv"]}]}
JSON
"$AX" mcp remote serve --config "$WORK/remote.json" --port 0 > "$WORK/remote.log" 2>&1 &
PIDS+=($!)
for _ in $(seq 1 150); do URL="$(grep -Eo 'http://127\.0\.0\.1:[0-9]+' "$WORK/remote.log" | head -1)"; [[ -n "$URL" ]] && break; sleep 0.2; done
URL="$URL/projects/srv/mcp"
(cd "$S" && "$AX" preflight --prompt x </dev/null >/dev/null 2>&1)
SRV_PROJECT="$(jget '["project_id"]' < "$S/.ax/offline/manifest.json")"
# Before any upload the agent has no manifest and uses the placeholder.
UNRESOLVED="$(publish "$C" "offline:unresolved-project" decision.recorded '{"body":"written before the project was known"}')"
out="$(cd "$C" && AX_REMOTE_KEY="$WRITE_KEY" "$AX" offline sync --remote "$URL" --json 2>&1)"
[[ "$(jget '["project_id"]' < "$C/.ax/offline/manifest.json" 2>/dev/null)" == "$SRV_PROJECT" ]] && check "a first upload completes the agent's spool and stamps the remote project" ok || check "first upload" "${out:0:400}"
# Afterwards the agent reads the project from the manifest, as protocol.md says.
for i in 1 2 3; do publish "$C" "$SRV_PROJECT" decision.recorded "{\"title\":\"Remote $i\",\"body\":\"uploaded marker-remote-$i\"}" >/dev/null; done
out="$(cd "$C" && AX_REMOTE_KEY="$READ_KEY" "$AX" offline sync --remote "$URL" --json 2>&1)"; rc=$?
n="$(sqlite3 "$S/.ax/ax.db" "SELECT COUNT(*) FROM memories WHERE source='offline'")"
[[ "$n" == 0 ]] && check "a read-only key cannot upload" ok || check "read key upload" "rc=$rc count=$n ${out:0:300}"
out="$(cd "$C" && AX_CLIENT_NAME=e2e-laptop AX_REMOTE_KEY="$WRITE_KEY" "$AX" offline sync --remote "$URL" --json 2>&1)"
n="$(sqlite3 "$S/.ax/ax.db" "SELECT COUNT(*) FROM memories WHERE source='offline'")"
[[ "$n" == 3 ]] && check "remote upload imports 3 events on the server" ok || check "remote upload" "count=$n ${out:0:400}"
st="$(cd "$C" && "$AX" offline list pending --json 2>&1)"
echo "$st" | grep -q "$UNRESOLVED" && check "the unresolved event waits on the client, not sent" ok || check "unresolved waits" "${st:0:300}"
c="$(cd "$C" && "$AX" offline status --json | jget '["status"]["synced"]')"
[[ "$c" == 3 ]] && check "the client keeps the receipts (3 synced)" ok || check "client receipts" "synced=$c"
out="$(cd "$C" && AX_REMOTE_KEY="$WRITE_KEY" "$AX" offline sync --remote "$URL" --json 2>&1)"
n="$(sqlite3 "$S/.ax/ax.db" "SELECT COUNT(*) FROM memories WHERE source='offline'")"
[[ "$n" == 3 ]] && check "a resend imports nothing twice" ok || check "resend" "count=$n"
out="$(cd "$S" && "$AX" offline clients --json 2>&1)"
echo "$out" | grep -q e2e-laptop && check "the server lists the client's last report" ok || check "clients" "${out:0:300}"
grep -qF "$WRITE_KEY" "$WORK/remote.log" "$S/.ax/offline/clients.json" 2>/dev/null && check "no key in server log or clients.json" "found" || check "no key in server log or clients.json" ok

echo "RESULT $PASS passed, $FAIL failed"
