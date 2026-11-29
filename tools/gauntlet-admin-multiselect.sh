#!/usr/bin/env bash
# Gauntlet for multi-select in ax-admin (docs/specs/admin-multiselect/SPEC.md).
#
#   tools/gauntlet-admin-multiselect.sh
#
# Unit tests, types and the hand-written mutants. Needs no build and no running
# server. The browser check is done by hand and is not part of this script.
# Every layer fails the run when it fails.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
UI="crates/ax-admin/web-ui"
step() { printf '\n== %s\n' "$*"; }

step "source state"
git rev-parse HEAD
git status --short -- "$UI/src" "$UI/package.json" tools/admin_multiselect_mutants.py | shasum -a 256 | cut -d' ' -f1
cat "$UI"/src/{selectionModel,bulkModel,useSelection,firstRowModel,useFirstRow}.ts "$UI"/src/Shell.tsx "$UI"/src/components/BulkBar.tsx "$UI"/src/pages/{policy,memory,specs,logs,files}.tsx | shasum -a 256 | cut -d' ' -f1
node --version

step "the new test files are in the test script"
for f in src/selectionModel.test.ts src/bulkModel.test.ts src/firstRowModel.test.ts; do
  grep -q "\"test\": .*$f" "$UI/package.json" || { echo "FAIL: $f is not in the test script"; exit 1; }
done
echo ok

step "unit tests (all of the web UI)"
(cd "$UI" && npm test 2>&1 | grep -E '^(✖|ℹ (tests|pass|fail))'; exit "${PIPESTATUS[0]}")

step "types"
(cd "$UI" && npm run typecheck >/dev/null)
echo "application and tests: no errors"

step "mutants"
python3 tools/admin_multiselect_mutants.py
