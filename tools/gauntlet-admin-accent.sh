#!/usr/bin/env bash
# Gauntlet for the ax-admin accent color (docs/specs/admin-accent-color/SPEC.md).
#
#   tools/gauntlet-admin-accent.sh                       # unit, types, build, gates, mutants
#   tools/gauntlet-admin-accent.sh AX_BINARY ADMIN_BINARY  # also the browser story
#
# Every layer fails the run when it fails.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
UI="crates/ax-admin/web-ui"
step() { printf '\n== %s\n' "$*"; }

step "source state"
git rev-parse HEAD
node --version

step "unit tests"
(cd "$UI" && npm test 2>&1 | grep -E '^ℹ (tests|pass|fail)'; exit "${PIPESTATUS[0]}")

step "types"
(cd "$UI" && npx tsc)
echo "application: no errors"
# The test configuration had errors in exclusionsModel.test.ts before this change; nothing else may fail.
TYPES="$(cd "$UI" && npx tsc -p tsconfig.tools.json || true)"
NEW="$(printf '%s\n' "$TYPES" | grep 'error TS' | grep -v '^src/exclusionsModel\.test\.ts' || true)"
[[ -z "$NEW" ]] || { echo "$NEW"; echo "FAIL: new type errors"; exit 1; }
echo "tests and browser story: $(printf '%s\n' "$TYPES" | grep -c 'error TS' || true) errors, all in the baseline file"
# Negative control: the filter lets an error in another file through.
printf 'src/accentModel.test.ts(1,1): error TS2532: x\n' | grep 'error TS' | grep -qv '^src/exclusionsModel\.test\.ts' || { echo "FAIL: the type filter cannot fail"; exit 1; }

step "production build"
(cd "$UI" && npx vite build 2>&1 | grep -E 'built in|error'; exit "${PIPESTATUS[0]}")

step "N5: no rule reads the old lime tokens"
GATE='var\(--lime|--lime(-dim)?:'
if grep -rnE "$GATE" "$UI/src"; then echo "FAIL: a lime token is left"; exit 1; fi
printf '.x { color: var(--lime-dim); }\n' | grep -qE "$GATE" || { echo "FAIL: the lime check cannot fail"; exit 1; }
echo "no lime token in $UI/src (control found one in a sample)"

step "N3: state colors are not set by a variant"
if grep -nE "data-accent=.*--(ok|warn|danger|info|env-c)" "$UI/src/styles/design.css"; then echo "FAIL: a variant sets a state color"; exit 1; fi
printf ":root[data-accent='x'] { --ok: red; }\n" | grep -qE "data-accent=.*--(ok|warn|danger|info|env-c)" || { echo "FAIL: the state color check cannot fail"; exit 1; }
echo "variants set accent tokens only"

step "mutants"
python3 tools/admin_accent_mutants.py

if [[ $# -ge 2 ]]; then
  step "browser story"
  tools/ax-admin-e2e.sh "$1" "$2" 2>&1 | grep -E '^[[:space:]]+[✓✘-]|passed|failed|e2e ok|FAIL'; exit "${PIPESTATUS[0]}"
else
  echo; echo "browser story: skipped (no binaries given)"
fi
