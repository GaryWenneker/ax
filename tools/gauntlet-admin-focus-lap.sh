#!/usr/bin/env bash
# Gauntlet for the ax-admin focus lap (docs/specs/admin-focus-lap/SPEC.md).
#
#   tools/gauntlet-admin-focus-lap.sh AX_BINARY              # all layers except mutation
#   tools/gauntlet-admin-focus-lap.sh AX_BINARY --mutation   # also the 8 mutants (about 10 minutes)
#
# Builds ax-admin itself (target-dev/debug/ax-admin), because the binary embeds
# the web UI. AX_E2E_ADMIN_PORT picks the test port (default 7099).
# Every layer fails the run when it fails.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
AX_BIN="${1:?path to the ax binary}"
MUTATION=0
[[ "${2:-}" == "--mutation" ]] && MUTATION=1
UI="crates/ax-admin/web-ui"
ADMIN_BIN="target-dev/debug/ax-admin"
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
printf 'e2e/admin.spec.ts(1,1): error TS2532: x\n' | grep 'error TS' | grep -qv '^src/exclusionsModel\.test\.ts' || { echo "FAIL: the type filter cannot fail"; exit 1; }

step "every locator assertion in the browser story is awaited"
FLOATING='^[[:space:]]*expect\(.*\)\.(not\.)?(toHaveCount|toBeVisible|toHaveText|toContainText|toHaveAttribute|toBeFocused)\('
if grep -nE "$FLOATING" "$UI/e2e/"*.spec.ts; then echo "FAIL: assertion without await"; exit 1; fi
printf "  expect(page.getByText('x')).toHaveCount(0);\n" | grep -qE "$FLOATING" || { echo "FAIL: the await check cannot fail"; exit 1; }
echo "ok (control found one in a sample)"

step "N5: the running light is as it was"
RUN="$(sed -n '/^@property --run-angle/,/^@keyframes border-run/p' "$UI/src/styles/design.css" | shasum -a 256 | cut -d' ' -f1)"
[[ "$RUN" == "63b40d8936987d371392b9f3eac2402bc8ca84ff8dc27015d0099d79800099ba" ]] || { echo "FAIL: .border-run changed ($RUN)"; exit 1; }
echo ".border-run block unchanged"

step "build ax-admin with the web UI"
cargo build -p ax-admin 2>&1 | grep -E '^error|Finished'

step "browser story"
tools/ax-admin-e2e.sh "$AX_BIN" "$ADMIN_BIN" 2>&1 | grep -E '^[[:space:]]+[✓✘-]|passed|failed|e2e ok|FAIL'
[[ "${PIPESTATUS[0]}" -eq 0 ]] || exit 1

if [[ $MUTATION -eq 1 ]]; then
  step "mutants"
  python3 tools/admin_focus_lap_mutants.py "$AX_BIN" "$ADMIN_BIN"
else
  echo; echo "mutants: skipped (pass --mutation)"
fi
