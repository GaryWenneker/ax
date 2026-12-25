#!/usr/bin/env bash
# Real run of ax-admin against a real headless Ax, driven by a browser.
#
#   tools/ax-admin-e2e.sh AX_BINARY AX_ADMIN_BINARY [--serve]
#
# Creates two throwaway projects in a temp directory, serves them with
# `ax mcp remote serve`, starts ax-admin against an empty configuration and runs
# the Playwright story in crates/ax-admin/web-ui/e2e. With --serve it prints the
# addresses and keys and keeps both servers running until Ctrl+C.
#
# This sandbox starts empty and is for the automated browser story. Its
# ax-admin always runs on the same port, 7099 (AX_E2E_ADMIN_PORT to change it);
# a busy port stops the run instead of picking another one. Manual testing uses
# your own ax-admin with its saved connections, on port 58784:
#   target-dev/release/ax-admin --port 58784 --no-open
#
# Nothing outside the temp directory is touched: HOME, the Ax usage database
# and the ax-admin configuration all point into it, and keys stay in memory.
set -euo pipefail

# macOS has no `timeout`; fall back to gtimeout (coreutils) or a small perl alarm.
if ! command -v timeout >/dev/null 2>&1; then
  if command -v gtimeout >/dev/null 2>&1; then
    timeout() { gtimeout "$@"; }
  else
    timeout() { local secs="$1"; shift; perl -e 'alarm shift; exec @ARGV or die "exec: $!"' "$secs" "$@"; }
  fi
fi

AX_BIN="$(cd "$(dirname "${1:?path to the ax binary}")" && pwd)/$(basename "$1")"
ADMIN_BIN="$(cd "$(dirname "${2:?path to the ax-admin binary}")" && pwd)/$(basename "$2")"
MODE="${3:-test}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
ADMIN_PORT="${AX_E2E_ADMIN_PORT:-7099}"
[[ -x "$AX_BIN" && -x "$ADMIN_BIN" ]] || { echo "binaries not found" >&2; exit 1; }
# A random id; Linux without uuidgen (minimal containers) reads the kernel's.
new_id() {
  if command -v uuidgen >/dev/null 2>&1; then uuidgen | tr 'A-Z' 'a-z'
  else cat /proc/sys/kernel/random/uuid; fi
}
if lsof -nP -iTCP:"$ADMIN_PORT" -sTCP:LISTEN >/dev/null 2>&1; then
  echo "port $ADMIN_PORT is in use (a test ax-admin still running?); stop it first:" >&2
  lsof -nP -iTCP:"$ADMIN_PORT" -sTCP:LISTEN >&2
  exit 1
fi

WORK="$(mktemp -d "${TMPDIR:-/tmp}/ax-admin-e2e.XXXXXX")"
WORK="$(cd "$WORK" && pwd -P)"
PIDS=()
cleanup() {
  for pid in "${PIDS[@]:-}"; do [[ -n "$pid" ]] && kill "$pid" 2>/dev/null || true; done
  wait 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT

export HOME="$WORK/home"
# Claude Code's override of ~/.claude would lead `ax statusline install` back to the real one.
unset CLAUDE_CONFIG_DIR
# The wiki publish step commits with git; the sandbox home has no git identity.
export GIT_AUTHOR_NAME="Ax e2e" GIT_AUTHOR_EMAIL="ax-e2e@example.invalid" GIT_COMMITTER_NAME="Ax e2e" GIT_COMMITTER_EMAIL="ax-e2e@example.invalid"
export AX_USAGE_DB="$WORK/home/usage.db"
export AX_TELEMETRY=0
# ax asks Claude and GitHub for plan use while it serves; never from a test run.
export AX_PLAN_FETCH=0
unset AX_MCP_TOOLS
mkdir -p "$HOME"
# Documentation pictures show a Claude Code account on a Max plan, so the Usage page shows the
# plan ax finds in ~/.claude.json (only the plan fields; no token, name or address).
if [ -n "${AX_E2E_SCREENSHOTS:-}" ]; then
  cat > "$HOME/.claude.json" <<'JSON'
{"oauthAccount":{"billingType":"stripe_subscription","organizationType":"claude_max","organizationRateLimitTier":"default_claude_max_20x"}}
JSON
fi

# No story may start a paid vendor runtime. A stand-in `claude` comes first on PATH for the
# servers and the CLI: it reads its input, prints three lines and a result, and fails when
# the input holds E2E-FAIL-ON-REQUEST. E2E-FAIL-ONCE fails the first such run only, and
# E2E-SLOW-ON-REQUEST takes 30 seconds, so a run can be seen running and queued behind it.
# A step of the Website Maintainer workflow (its prompt starts "Website Maintainer step: <step>")
# gets the JSON its output schema asks for; inspect answers needsUpdate false when the input holds
# E2E-NEEDS-UPDATE:false. Its deploy step is a stand-in: it appends a line to claude.deploys
# beside this script and deploys nothing; no step uses the network.
# The harness stops when another `claude` would be found.
mkdir -p "$WORK/bin"
cat > "$WORK/bin/claude" <<'SH'
#!/bin/sh
input=$(cat)
case "$input" in *E2E-FAIL-ON-REQUEST*) echo "e2e: the stand-in runtime fails on request" >&2; exit 1;; esac
case "$input" in *E2E-FAIL-ONCE*) [ -e "$0.failed-once" ] || { : > "$0.failed-once"; echo "e2e: the stand-in runtime fails once on request" >&2; exit 1; };; esac
case "$input" in *E2E-SLOW-ON-REQUEST*) sleep 30;; esac
answer=
case "$input" in
  *"Website Maintainer step: inspect"*)
    case "$input" in
      *E2E-NEEDS-UPDATE:false*) answer='{\"needsUpdate\":false,\"summary\":\"e2e: the site matches the product\"}';;
      *) answer='{\"needsUpdate\":true,\"summary\":\"e2e: the install page names an old command\"}';;
    esac;;
  *"Website Maintainer step: update"*) answer='{\"changed\":true,\"files\":[\"site/install.md\"]}';;
  *"Website Maintainer step: validate"*) answer='{\"passed\":true,\"report\":\"e2e: build and link check passed\"}';;
  *"Website Maintainer step: deploy"*)
    echo "e2e stand-in deploy" >> "$0.deploys"
    answer='{\"deployed\":true,\"report\":\"e2e stand-in deploy: nothing left this machine\"}';;
esac
# `claude -p --output-format json` prints one object and nothing else; ax reads its `result`.
if [ -n "$answer" ]; then
  printf '{"result":"%s","total_cost_usd":null}\n' "$answer"
  exit 0
fi
echo "e2e stand-in runtime: line one"
echo "e2e stand-in runtime: line two"
echo '{"result":"e2e done","total_cost_usd":null}'
SH
chmod +x "$WORK/bin/claude"
export PATH="$WORK/bin:$PATH"
[[ "$(command -v claude)" == "$WORK/bin/claude" ]] || { echo "the stand-in claude is not the one on PATH" >&2; exit 1; }

# API keys are 32 hex characters from od, which every image has (no uuidgen needed).
random_hex() { od -An -tx1 -N16 /dev/urandom | tr -d ' \n'; }
CONTEXT_KEY="e2e-context-$(random_hex)"
ADMIN_KEY="e2e-admin-$(random_hex)"
BETA_KEY="e2e-beta-$(random_hex)"
# sha256sum, or shasum where it is missing (macOS).
if command -v sha256sum >/dev/null 2>&1; then
  sha() { printf '%s' "$1" | sha256sum | cut -d' ' -f1; }
else
  sha() { printf '%s' "$1" | shasum -a 256 | cut -d' ' -f1; }
fi

for project in alpha beta; do
  mkdir -p "$WORK/$project"
  printf 'pub fn remote_fixture() -> u32 { 1 }\n' > "$WORK/$project/lib.rs"
  # No terminal input: from an interactive shell `ax init` would wait, unseen, on its agent installer.
  # `--profile full`: a new project starts clean since main's seeding change; the suites need the bundled rules and skills.
  # AX_INIT_IDES=claude: without an answer `ax init` connects every IDE it finds on this computer, and
  # each one adds its own files to the project (GEMINI.md for Gemini, for example). The indexed nodes,
  # and with them the picture of the Architecture map, would then differ per computer. The stand-in
  # `claude` above is the one agent every sandbox has, so that is the one connected.
  (cd "$WORK/$project" && AX_INIT_IDES=claude "$AX_BIN" init . --profile full </dev/null >/dev/null 2>&1 && "$AX_BIN" index . </dev/null >/dev/null 2>&1)
  [[ -f "$WORK/$project/.ax/ax.db" ]] || { echo "ax init failed for $project" >&2; exit 1; }
done

# Specs for the nested plans story (docs/specs/admin-nested-plans/SPEC.md): "Billing" with
# two plans, the second with two revisions, and "Search" without a plan.
seed_spec() { # command json
  (cd "$WORK/alpha" && "$AX_BIN" "$1" "$2" </dev/null) | grep -q '"ok":true' || { echo "seeding with ax $1 failed" >&2; exit 1; }
}
seed_spec spec-create '{"projectId":"alpha","specId":"billing","specTitle":"Billing","specBody":"# Billing\n\nCharge the recorded amount.","planId":"ledger","planTitle":"Ledger","planBody":"# Ledger\n\nRecord the ledger.","sessionId":"e2e","turnId":"seed-1"}'
seed_spec spec-plan '{"projectId":"alpha","specId":"billing","planId":"ledger-alt","planTitle":"Other ledger","planBody":"# Other ledger\n\nRecord it another way.","sessionId":"e2e","turnId":"seed-2"}'
seed_spec spec-revise '{"planId":"ledger-alt","basedOn":1,"body":"# Other ledger\n\nRecord it another way, then check the total.","sessionId":"e2e","turnId":"seed-3"}'
seed_spec spec-import '{"projectId":"alpha","specId":"search","specTitle":"Search","specBody":"# Search\n\nFind the recorded amount.","sessionId":"e2e","turnId":"seed-4"}'

# AX_E2E_SEED_ORCHESTRATION=1 (SPEC-07 U14): alpha gets agent orchestration on, with agents, a
# schedule, a workflow, an event and finished runs, executed by the stand-in runtime above.
# Off by default, so the other specs see alpha as before.
export AX_E2E_SEEDED="${AX_E2E_SEED_ORCHESTRATION:-0}"
if [[ "$AX_E2E_SEEDED" == 1 ]]; then
  seed_ax() { (cd "$WORK/alpha" && "$AX_BIN" "$@" </dev/null >/dev/null 2>&1) || { echo "seeding with ax $* failed" >&2; exit 1; }; }
  (cd "$WORK/alpha" && git init -q && git add -A && git commit -qm "e2e seed") || { echo "git init of alpha failed" >&2; exit 1; }
  seed_ax settings set orchestration.enabled=true orchestration.defaultRuntime=claude
  # Project memory: two topic notes, one with a decision added later.
  seed_ax notes set release-flow --description "How this project is released" --body "Run the Release workflow by hand after CI is green."
  seed_ax notes append release-flow "Publish the site after each release"
  seed_ax notes set billing --description "Money rules for invoices" --body "Amounts are integer cents; never floats."
  seed_ax notes set admin-ui --description "AX Admin conventions: blades for editing, named session links, coloured code" --body "$(printf 'How AX Admin must look and behave:\n\n- **Compact rows**, clear hierarchy, quiet icon actions.\n- Edit, create and view items in a **blade**.\n- Every session id is a link with the session name.\n- Code is coloured through \x60components/Code.tsx\x60:\n\n\x60\x60\x60json\n{ \"blade\": true, \"infiniteScroll\": true }\n\x60\x60\x60\n')"
  # Memories that History finds by a question in plain words.
  seed_ax remember --kind decision --title "Invoices round to whole cents" "Invoice totals are rounded to whole cents before they are stored, so the ledger and the invoice agree."
  seed_ax remember --kind bug_fix --title "Ledger total was off by one cent" "The ledger summed floats; it now sums integer cents."
  cat > "$WORK/seed-writer.yaml" <<'YAML'
id: e2e-writer
name: e2e-writer
description: Writes notes in the seeded project
vendor: claude
grants: { network: unenforced-accepted, filesystem: unenforced-accepted, tools: unenforced-accepted, git: unenforced-accepted, deploy: unenforced-accepted }
YAML
  printf 'id: e2e-reviewer\nname: e2e-reviewer\ndescription: Reviews the seeded project\nvendor: claude\n' > "$WORK/seed-reviewer.yaml"
  seed_ax agent create "$WORK/seed-writer.yaml"
  seed_ax agent create "$WORK/seed-reviewer.yaml"
  seed_ax agent enable e2e-writer
  seed_ax agent enable e2e-reviewer
  printf '{"id":"e2e-nightly","agent":"e2e-writer","trigger":{"kind":"cron","expression":"30 2 * * *"},"timezone":"Europe/Amsterdam","overlap":"skip","missed":"skip","prompt":"nightly notes"}' > "$WORK/seed-schedule.json"
  seed_ax schedule create "$WORK/seed-schedule.json" --create
  printf '{"id":"e2e-release","name":"E2E release","nodes":[{"id":"write","kind":"agent","agent":"e2e-writer","prompt":"Write the release notes for {{input}}"},{"id":"sign-off","kind":"approval","needs":["write"]}]}' > "$WORK/seed-workflow.json"
  seed_ax workflow create "$WORK/seed-workflow.json" --create
  seed_ax event emit custom.e2e-seeded --source e2e --payload '{"branch":"e2e-main"}'
  # A completed run, a run that fails, and a run the restriction check blocks (the reviewer has no grants).
  seed_ax agent run e2e-writer --prompt "write the notes" --no-wait
  seed_ax agent run e2e-writer --prompt "E2E-FAIL-ON-REQUEST" --no-wait
  seed_ax agent run e2e-reviewer --prompt "review" --no-wait
  # A workflow run: its agent node runs, then it waits at the approval node.
  seed_ax workflow run e2e-release
  (cd "$WORK/alpha" && timeout 120 "$AX_BIN" schedule serve --once </dev/null >"$WORK/seed-serve.log" 2>&1) || { echo "the seeded runs did not finish" >&2; cat "$WORK/seed-serve.log" >&2; exit 1; }
  grep -q "is completed" "$WORK/seed-serve.log" || { echo "no seeded run completed" >&2; cat "$WORK/seed-serve.log" >&2; exit 1; }
fi

cat > "$WORK/remote-mcp.json" <<JSON
{
  "public_url": "https://ax.example.test",
  "oauth": {"built_in": true, "issuer": "https://ax.example.test/oauth", "jwks_uri": "https://ax.example.test/oauth/jwks"},
  "projects": [
    {"id": "alpha", "root": "$WORK/alpha", "subjects": ["owner"]},
    {"id": "beta", "root": "$WORK/beta", "subjects": ["owner"]}
  ],
  "api_keys": [
    {"id": "context", "sha256": "$(sha "$CONTEXT_KEY")", "projects": ["alpha"]},
    {"id": "admin", "sha256": "$(sha "$ADMIN_KEY")", "projects": ["alpha"], "write": true, "admin": true},
    {"id": "beta", "sha256": "$(sha "$BETA_KEY")", "projects": ["beta"]}
  ]
}
JSON

wait_for() { # file pattern
  for _ in $(seq 1 150); do
    grep -Eo "$2" "$1" 2>/dev/null | head -1 && return 0
    sleep 0.2
  done
  echo "timed out waiting for $2 in $1:" >&2; cat "$1" >&2; return 1
}

# Replication (a build with the `replication` feature): its credentials come from the environment, so
# the story never touches the credential store of this computer.
REPLICATION_TOKEN="e2e-replication-$(new_id)"
REPLICATION_CONTROL="e2e-control-$(new_id)"
REPLICATION=0
# The `ax server` commands exist when the build has replication: the headless
# build by default, and not one built without that feature.
"$AX_BIN" server --help >/dev/null 2>&1 && REPLICATION=1
AX_COMMAND_CENTER_REPLICATION_TOKEN="$REPLICATION_TOKEN" AX_COMMAND_CENTER_NODE_CONTROL="$REPLICATION_CONTROL" \
  "$AX_BIN" mcp remote serve --config "$WORK/remote-mcp.json" --port 0 > "$WORK/remote.log" 2>&1 &
PIDS+=($!)
REMOTE="$(wait_for "$WORK/remote.log" 'http://127\.0\.0\.1:[0-9]+')"

AX_ADMIN_HOME="$WORK/admin-home" AX_ADMIN_SECRET_STORE=memory \
  "$ADMIN_BIN" --port "$ADMIN_PORT" --no-open > "$WORK/admin.log" 2>&1 &
PIDS+=($!)
ADMIN="$(wait_for "$WORK/admin.log" 'http://127\.0\.0\.1:[0-9]+')"

export AX_ADMIN_URL="$ADMIN"
export AX_E2E_ALPHA_URL="$REMOTE/projects/alpha/mcp"
export AX_E2E_BETA_URL="$REMOTE/projects/beta/mcp"
export AX_E2E_ALPHA_DIR="$WORK/alpha"
# The headless ax itself, for stories that seed a project through its CLI.
export AX_E2E_AX_BIN="$AX_BIN"
# For the leak checks of the API keys story: a new key must reach none of these.
export AX_E2E_REMOTE_CONFIG="$WORK/remote-mcp.json" AX_E2E_REMOTE_LOG="$WORK/remote.log" AX_E2E_ADMIN_LOG="$WORK/admin.log"
export AX_E2E_REPLICATION="$REPLICATION" AX_E2E_REPLICATION_TOKEN="$REPLICATION_TOKEN" AX_E2E_REPLICATION_CONTROL="$REPLICATION_CONTROL"
export AX_E2E_CONTEXT_KEY="$CONTEXT_KEY" AX_E2E_ADMIN_KEY="$ADMIN_KEY" AX_E2E_BETA_KEY="$BETA_KEY"

if [[ "$MODE" == "--serve" ]]; then
  cat <<INFO
ax-admin:        $ADMIN
alpha (context): $AX_E2E_ALPHA_URL   key: $CONTEXT_KEY
alpha (admin):   $AX_E2E_ALPHA_URL   key: $ADMIN_KEY
beta (context):  $AX_E2E_BETA_URL   key: $BETA_KEY
Ctrl+C stops both servers and deletes $WORK
INFO
  wait
  exit 0
fi

# AX_E2E_PLAYWRIGHT_ARGS passes extra arguments, for example --grep-invert "access:" while a step is unfinished.
# shellcheck disable=SC2086
(cd "$ROOT/crates/ax-admin/web-ui" && eval "npx playwright test ${AX_E2E_PLAYWRIGHT_ARGS:-}")

# A9: keys never reach the configuration file or either process log.
for secret in "$CONTEXT_KEY" "$ADMIN_KEY" "$BETA_KEY"; do
  if grep -rF -- "$secret" "$WORK/admin-home" "$WORK/admin.log" 2>/dev/null; then
    echo "FAIL: a key was written by ax-admin" >&2; exit 1
  fi
done
echo "e2e ok: no key in ax-admin's files or log"
