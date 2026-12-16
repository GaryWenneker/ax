#!/usr/bin/env bash
# Shared agents, skills and rules in AX Admin, end to end.
#
#   tools/ax-admin-shared-policy-e2e.sh AX_BINARY AX_ADMIN_BINARY [--serve]
#
# Makes a throwaway git project, commits a rule as "you", then a colleague's
# commit (a second git author) that adds a GitHub Copilot agent, a Cursor rule,
# a Claude Code skill and a Copilot instruction that clashes with your rule.
# Serves the project with `ax mcp remote serve`, starts ax-admin against an
# empty configuration and runs e2e/shared-policy.spec.ts. With --serve it
# prints the addresses and the key and keeps both running until Ctrl+C.
#
# Ports: AX_E2E_SHARED_PORT (ax, default 7311) and AX_E2E_SHARED_ADMIN_PORT
# (ax-admin, default 7310). Nothing outside the temp directory is touched.
set -euo pipefail

AX_BIN="$(cd "$(dirname "${1:?path to the ax binary}")" && pwd)/$(basename "$1")"
ADMIN_BIN="$(cd "$(dirname "${2:?path to the ax-admin binary}")" && pwd)/$(basename "$2")"
MODE="${3:-test}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
AX_PORT="${AX_E2E_SHARED_PORT:-7311}"
ADMIN_PORT="${AX_E2E_SHARED_ADMIN_PORT:-7310}"
for port in "$AX_PORT" "$ADMIN_PORT"; do
  if lsof -nP -iTCP:"$port" -sTCP:LISTEN >/dev/null 2>&1; then
    echo "port $port is in use; pick another with AX_E2E_SHARED_PORT / AX_E2E_SHARED_ADMIN_PORT" >&2
    exit 1
  fi
done

WORK="$(mktemp -d "${TMPDIR:-/tmp}/ax-shared-policy-e2e.XXXXXX")"
WORK="$(cd "$WORK" && pwd -P)"
PIDS=()
cleanup() {
  for pid in "${PIDS[@]:-}"; do [[ -n "$pid" ]] && kill "$pid" 2>/dev/null || true; done
  wait 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT

export HOME="$WORK/home"
export AX_USAGE_DB="$WORK/home/usage.db"
export AX_TELEMETRY=0
export GIT_CONFIG_NOSYSTEM=1
unset AX_MCP_TOOLS
mkdir -p "$HOME"

P="$WORK/team"
mkdir -p "$P"
put() { mkdir -p "$(dirname "$P/$1")"; printf '%s' "$2" > "$P/$1"; }
commit_as() { # name email message
  git -C "$P" add -A
  git -C "$P" -c user.name="$1" -c user.email="$2" -c commit.gpgsign=false -c core.hooksPath=/dev/null commit -qm "$3"
}

git -C "$P" init -q -b main
git -C "$P" config user.name "You"
git -C "$P" config user.email "you@example.test"
printf 'pub fn shared_policy_fixture() -> u32 { 1 }\n' > "$P/lib.rs"
put .cursor/rules/style.mdc $'---\ndescription: House style\nglobs: "**/*.ts"\n---\nIndent with tabs.\n'
(cd "$P" && "$AX_BIN" init . --profile full </dev/null >/dev/null 2>&1 && "$AX_BIN" index . </dev/null >/dev/null 2>&1)
[[ -f "$P/.ax/ax.db" ]] || { echo "ax init failed" >&2; exit 1; }
grep -qx '.ax/' "$P/.gitignore" 2>/dev/null || printf '.ax/\n' >> "$P/.gitignore"
put .cursor/skills/deploy/SKILL.md $'---\nname: deploy\ndescription: Ship a build\n---\n# Deploy\n\n## When\n\n- After a merge to main\n- Before a release tag\n\n## Steps\n\n1. cargo build --release -p ax-cli\n2. Copy the binary to ~/.local/bin\n3. Run ax --version\n4. Restart the daemon\n\n## Check\n\nThe version matches the tag.\nThe daemon answers on port 7081.\n'
commit_as "You" "you@example.test" "Your house style and ax"
# The first look records HEAD; the colleague's commit below moves it.
(cd "$P" && "$AX_BIN" sync . </dev/null >/dev/null 2>&1) || true

put .github/agents/reviewer.agent.md $'---\nname: reviewer\ndescription: Reviews pull requests for risky changes\ntools: [\'read\', \'search\']\n---\nRead the diff and list the risky changes first.\n'
put .github/agents/planner.agent.md $'---\nname: planner\ndescription: Plans work and hands it over\nhandoffs:\n  - label: Start\n    agent: implementer\n---\nWrite a plan, then hand it over.\n'
put .cursor/rules/testing.mdc $'---\ndescription: Every change has a test\nglobs: "**/*.rs"\n---\nAdd a unit test with every change.\n'
put .claude/skills/release/SKILL.md $'---\nname: release\ndescription: Cut a release\n---\n1. Bump the version.\n2. Tag and push.\n'
put .github/instructions/style.instructions.md $'---\napplyTo: "**/*.ts"\n---\nIndent with two spaces.\n'
put .claude/skills/deploy/SKILL.md $'---\nname: deploy\ndescription: Ship a build to every machine\n---\n# Deploy\n\n## When\n\n- After a merge to main\n- After a hotfix\n- Before a release tag\n\n## Steps\n\n1. cargo build --release -p ax-cli -p ax-admin\n2. Copy both binaries to ~/.local/bin with mv, not cp\n3. Run ax --version\n4. Restart the daemon\n\n## Check\n\nThe version matches the tag.\nThe daemon answers on port 7081.\n'
commit_as "Ada Colleague" "ada@example.test" "Share the team's agents, skills and rules"
(cd "$P" && "$AX_BIN" sync . </dev/null >/dev/null 2>&1) || true

KEY="e2e-shared-$(uuidgen | tr 'A-Z' 'a-z')"
sha() { printf '%s' "$1" | shasum -a 256 | cut -d' ' -f1; }
cat > "$WORK/remote-mcp.json" <<JSON
{
  "public_url": "https://ax.example.test",
  "oauth": {"built_in": true, "issuer": "https://ax.example.test/oauth", "jwks_uri": "https://ax.example.test/oauth/jwks"},
  "projects": [{"id": "team", "root": "$P", "subjects": ["owner"]}],
  "api_keys": [{"id": "admin", "sha256": "$(sha "$KEY")", "projects": ["team"], "write": true, "admin": true}]
}
JSON

"$AX_BIN" mcp remote serve --config "$WORK/remote-mcp.json" --bind 127.0.0.1 --port "$AX_PORT" > "$WORK/remote.log" 2>&1 &
PIDS+=($!)
for _ in $(seq 1 150); do curl -fs "http://127.0.0.1:$AX_PORT/health" >/dev/null 2>&1 && break; sleep 0.2; done
curl -fs "http://127.0.0.1:$AX_PORT/health" >/dev/null || { echo "ax did not start" >&2; cat "$WORK/remote.log" >&2; exit 1; }

mkdir -p "$WORK/admin"
AX_ADMIN_HOME="$WORK/admin" AX_ADMIN_SECRET_STORE=memory "$ADMIN_BIN" --port "$ADMIN_PORT" --no-open > "$WORK/admin.log" 2>&1 &
PIDS+=($!)
for _ in $(seq 1 100); do curl -fs "http://127.0.0.1:$ADMIN_PORT/" >/dev/null 2>&1 && break; sleep 0.2; done

export AX_ADMIN_URL="http://127.0.0.1:$ADMIN_PORT"
export AX_E2E_SHARED_URL="http://127.0.0.1:$AX_PORT/projects/team/mcp"
export AX_E2E_SHARED_KEY="$KEY"
export AX_E2E_SHARED_ROOT="$P"
if [[ "$MODE" == "--serve" ]]; then
  echo "ax-admin: $AX_ADMIN_URL"
  echo "ax:       $AX_E2E_SHARED_URL"
  echo "key:      $KEY"
  echo "project:  $P"
  echo "Ctrl+C stops both."
  wait
else
  cd "$ROOT/crates/ax-admin/web-ui"
  npx playwright test e2e/shared-policy.spec.ts ${AX_E2E_PLAYWRIGHT_ARGS:-}
fi
