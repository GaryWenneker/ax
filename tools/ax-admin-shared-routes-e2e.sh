#!/usr/bin/env bash
# What colleagues share reaches you by three routes, end to end:
# the repository, a shared global location and a shared ax server.
#
#   tools/ax-admin-shared-routes-e2e.sh AX_BINARY AX_ADMIN_BINARY [--serve]
#
# Two throwaway HOMEs:
#   colleague: a team project with agents, skills and rules in .agents, served
#              by `ax mcp remote serve` (the shared server), and a team policy
#              git repository (bare) with global rules, skills and agents;
#   you:       a project with a rule that clashes with the team repo and an
#              agent a colleague committed, initialized with
#              `ax init --shared-policy <team repo>`, served for ax-admin.
# Then ax-admin (your HOME) runs e2e/shared-routes.spec.ts. Ports 7330-7339:
# AX_E2E_ROUTES_BASE (default 7330) is ax-admin, +1 the shared server, +2 your ax.
# Nothing outside the temp directory is touched.
set -euo pipefail

AX_BIN="$(cd "$(dirname "${1:?path to the ax binary}")" && pwd)/$(basename "$1")"
ADMIN_BIN="$(cd "$(dirname "${2:?path to the ax-admin binary}")" && pwd)/$(basename "$2")"
MODE="${3:-test}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BASE="${AX_E2E_ROUTES_BASE:-7330}"
ADMIN_PORT="$BASE"
TEAM_PORT="$((BASE + 1))"
MY_PORT="$((BASE + 2))"
for port in "$ADMIN_PORT" "$TEAM_PORT" "$MY_PORT"; do
  if lsof -nP -iTCP:"$port" -sTCP:LISTEN >/dev/null 2>&1; then
    echo "port $port is in use; pick another base with AX_E2E_ROUTES_BASE" >&2
    exit 1
  fi
done

WORK="$(mktemp -d "${TMPDIR:-/tmp}/ax-shared-routes-e2e.XXXXXX")"
WORK="$(cd "$WORK" && pwd -P)"
PIDS=()
cleanup() {
  for pid in "${PIDS[@]:-}"; do [[ -n "$pid" ]] && kill "$pid" 2>/dev/null || true; done
  wait 2>/dev/null || true
  for _ in 1 2 3 4 5; do rm -rf "$WORK" 2>/dev/null && break; sleep 1; done
  rm -rf "$WORK" || true
}
trap cleanup EXIT

export AX_TELEMETRY=0
export GIT_CONFIG_NOSYSTEM=1
export GIT_CONFIG_GLOBAL=/dev/null
unset AX_MCP_TOOLS

put() { mkdir -p "$(dirname "$1")"; printf '%s' "$2" > "$1"; }
commit_as() { # dir name email message
  git -C "$1" add -A
  git -C "$1" -c user.name="$2" -c user.email="$3" -c commit.gpgsign=false -c core.hooksPath=/dev/null commit -qm "$4"
}
sha() { printf '%s' "$1" | shasum -a 256 | cut -d' ' -f1; }
serve() { # home config port log
  HOME="$1" AX_USAGE_DB="$1/usage.db" "$AX_BIN" mcp remote serve --config "$2" --bind 127.0.0.1 --port "$3" > "$4" 2>&1 &
  PIDS+=($!)
  LAST_PID=$!
  for _ in $(seq 1 150); do curl -fs "http://127.0.0.1:$3/health" >/dev/null 2>&1 && break; sleep 0.2; done
  curl -fs "http://127.0.0.1:$3/health" >/dev/null || { echo "ax on $3 did not start" >&2; cat "$4" >&2; exit 1; }
}
config() { # file project-id root key
  cat > "$1" <<JSON
{
  "public_url": "https://ax.example.test",
  "oauth": {"built_in": true, "issuer": "https://ax.example.test/oauth", "jwks_uri": "https://ax.example.test/oauth/jwks"},
  "projects": [{"id": "$2", "root": "$3", "subjects": ["owner"]}],
  "api_keys": [{"id": "admin", "sha256": "$(sha "$4")", "projects": ["$2"], "write": true, "admin": true}]
}
JSON
}

# --- The colleague ---------------------------------------------------------
CH="$WORK/colleague"; mkdir -p "$CH"
T="$CH/team"; mkdir -p "$T"
git -C "$T" init -q -b main
printf 'pub fn team() -> u32 { 1 }\n' > "$T/lib.rs"
printf '.ax/\n' > "$T/.gitignore"
put "$T/.agents/agents/team-reviewer.md" $'---\nname: team-reviewer\ndescription: Reviews changes the way the team agreed\n---\nList the risky changes first, then the missing tests.\n'
put "$T/.agents/skills/team-deploy/SKILL.md" $'---\nname: team-deploy\ndescription: Deploy the team service\n---\n1. Run the checks.\n2. Deploy with the team script.\n'
put "$T/.agents/rules/team-style.mdc" $'---\nid: team-style\nlevel: WARNING\nalwaysApply: true\n---\nName things after what they do.\n'
commit_as "$T" "Ada Colleague" "ada@example.test" "Team agents, skills and rules"
(cd "$T" && HOME="$CH" "$AX_BIN" init . --non-interactive --profile clean --no-hooks </dev/null >"$WORK/team-init.log" 2>&1) || { cat "$WORK/team-init.log" >&2; exit 1; }
(cd "$T" && HOME="$CH" "$AX_BIN" sync . </dev/null >/dev/null 2>&1) || true
TEAM_KEY="e2e-team-$(uuidgen | tr 'A-Z' 'a-z')"
config "$WORK/team-mcp.json" team "$T" "$TEAM_KEY"
serve "$CH" "$WORK/team-mcp.json" "$TEAM_PORT" "$WORK/team.log"
TEAM_PID="$LAST_PID"

# The team policy repository: global rules, skills and agents, and private
# policy that must never show.
G="$CH/team-policy"; mkdir -p "$G"
git -C "$G" init -q -b main
put "$G/rules/global-tabs.md" $'---\nid: global-tabs\nlevel: INFO\nalwaysApply: true\n---\nIndent with tabs.\n'
put "$G/skills/global-onboarding/SKILL.md" $'---\nname: global-onboarding\ndescription: Onboard a new colleague\n---\nWalk through the repositories and the on-call rota.\n'
put "$G/agents/global-helper.md" $'---\nname: global-helper\ndescription: Answers questions about the team way of working\n---\nAnswer from the team handbook.\n'
put "$G/policy-private/secret-rule.md" $'---\nid: secret-rule\n---\nNever shown.\n'
put "$G/rules/policy-inactive/old-rule.md" $'---\nid: old-rule\n---\nNever shown.\n'
commit_as "$G" "Ada Colleague" "ada@example.test" "Team policy"
git clone -q --bare "$G" "$WORK/team-policy.git"

# --- You -------------------------------------------------------------------
MH="$WORK/you"; mkdir -p "$MH"
M="$MH/app"; mkdir -p "$M"
git -C "$M" init -q -b main
printf 'pub fn app() -> u32 { 1 }\n' > "$M/lib.rs"
printf '.ax/\n' > "$M/.gitignore"
put "$M/.agents/rules/global-tabs.mdc" $'---\nid: global-tabs\nlevel: INFO\nalwaysApply: true\n---\nIndent with two spaces.\n'
commit_as "$M" "You" "you@example.test" "Our own indentation rule"
put "$M/.claude/agents/repo-helper.md" $'---\nname: repo-helper\ndescription: Helps with this repository\n---\nKnow the layout of this repository.\n'
commit_as "$M" "Ada Colleague" "ada@example.test" "A helper for this repository"
(cd "$M" && HOME="$MH" GIT_CONFIG_GLOBAL=/dev/null "$AX_BIN" init . --non-interactive --profile clean --no-hooks --shared-policy "$WORK/team-policy.git" </dev/null >"$WORK/my-init.log" 2>&1) || { cat "$WORK/my-init.log" >&2; exit 1; }
[[ -d "$MH/.ax/shared/team-policy/rules" ]] || { echo "ax init --shared-policy did not clone the team repo" >&2; cat "$WORK/my-init.log" >&2; exit 1; }
MY_KEY="e2e-you-$(uuidgen | tr 'A-Z' 'a-z')"
config "$WORK/my-mcp.json" app "$M" "$MY_KEY"
serve "$MH" "$WORK/my-mcp.json" "$MY_PORT" "$WORK/my.log"

# A folder on a synced drive (a Google Drive in the File Provider layout), which
# the Sources blade finds by itself and adds with one click.
D="$MH/Library/CloudStorage/GoogleDrive-team@example.test/My Drive/team-notes"
put "$D/rules/drive-commits.md" $'---\nid: drive-commits\nlevel: INFO\nalwaysApply: true\n---\nWrite commit messages in the imperative.\n'

mkdir -p "$WORK/admin"
HOME="$MH" AX_ADMIN_HOME="$WORK/admin" AX_ADMIN_SECRET_STORE=memory AX_ADMIN_AX_BINARY="$AX_BIN" \
  AX_ADMIN_ENVIRONMENTS_FILE="$WORK/admin/environments.json" \
  "$ADMIN_BIN" --port "$ADMIN_PORT" --no-open > "$WORK/admin.log" 2>&1 &
PIDS+=($!)
for _ in $(seq 1 100); do curl -fs "http://127.0.0.1:$ADMIN_PORT/" >/dev/null 2>&1 && break; sleep 0.2; done

export AX_ADMIN_URL="http://127.0.0.1:$ADMIN_PORT"
export AX_E2E_ROUTES_TEAM_URL="http://127.0.0.1:$TEAM_PORT/projects/team/mcp"
export AX_E2E_ROUTES_TEAM_KEY="$TEAM_KEY"
export AX_E2E_ROUTES_TEAM_PID="$TEAM_PID"
export AX_E2E_ROUTES_MY_URL="http://127.0.0.1:$MY_PORT/projects/app/mcp"
export AX_E2E_ROUTES_MY_KEY="$MY_KEY"
export AX_E2E_ROUTES_MY_ROOT="$M"
export AX_E2E_ROUTES_DRIVE="$D"
export AX_E2E_ROUTES_MY_HOME="$MH"
export AX_E2E_ROUTES_ADMIN_HOME="$WORK/admin"
if [[ "$MODE" == "--serve" ]]; then
  echo "ax-admin: $AX_ADMIN_URL"
  echo "your ax:  $AX_E2E_ROUTES_MY_URL  key $MY_KEY"
  echo "team ax:  $AX_E2E_ROUTES_TEAM_URL  key $TEAM_KEY"
  echo "drive:    $D"
  echo "Ctrl+C stops all."
  wait
else
  cd "$ROOT/crates/ax-admin/web-ui"
  npx playwright test e2e/shared-routes.spec.ts ${AX_E2E_PLAYWRIGHT_ARGS:-}
fi
