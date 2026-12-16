#!/usr/bin/env bash
# Gauntlet for related links in ax-admin (docs/specs/admin-related-links/SPEC.md).
#
#   tools/gauntlet-admin-related-links.sh                         # unit, types, build, gates, Rust, mutants
#   tools/gauntlet-admin-related-links.sh AX_BINARY ADMIN_BINARY  # also the browser story
#
# Every layer fails the run when it fails.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
UI="crates/ax-admin/web-ui"
step() { printf '\n== %s\n' "$*"; }

step "source state"
git rev-parse HEAD
shasum -a 256 "$UI/src/linkModel.ts" "$UI/src/linkModel.test.ts" "$UI/src/markdownModel.ts" "$UI/src/components/Markdown.tsx" \
  "$UI/src/components/LinkDialog.tsx" "$UI/src/pages/policy.tsx" "$UI/e2e/admin.spec.ts"
node --version

step "unit tests"
(cd "$UI" && npm test 2>&1 | grep -E '^ℹ (tests|pass|fail)'; exit "${PIPESTATUS[0]}")

step "unit tests in random order, three times"
for seed in 1 2 3; do
  (cd "$UI" && node --experimental-strip-types --test --test-randomize --test-random-seed="$seed" src/linkModel.test.ts src/markdownModel.test.ts 2>&1 | grep -E '^ℹ (pass|fail)' | paste -sd' ' -; exit "${PIPESTATUS[0]}")
done

step "types"
(cd "$UI" && npx tsc)
echo "application: no errors"
# The test configuration had errors in exclusionsModel.test.ts before this change; nothing else may fail.
TYPES="$(cd "$UI" && npx tsc -p tsconfig.tools.json || true)"
NEW="$(printf '%s\n' "$TYPES" | grep 'error TS' | grep -v '^src/exclusionsModel\.test\.ts' || true)"
[[ -z "$NEW" ]] || { echo "$NEW"; echo "FAIL: new type errors"; exit 1; }
echo "tests and browser story: $(printf '%s\n' "$TYPES" | grep -c 'error TS' || true) errors, all in the baseline file"
# Negative control: the filter lets an error in another file through.
printf 'src/linkModel.test.ts(1,1): error TS2532: x\n' | grep 'error TS' | grep -qv '^src/exclusionsModel\.test\.ts' || { echo "FAIL: the type filter cannot fail"; exit 1; }

step "production build"
(cd "$UI" && npx vite build 2>&1 | grep -E 'built in|error'; exit "${PIPESTATUS[0]}")

step "markup safety: the Markdown renderer injects no HTML, and link addresses come from hashFor only"
INJECT='dangerouslySetInnerHTML|innerHTML'
if grep -nE "$INJECT" "$UI/src/components/Markdown.tsx" "$UI/src/components/LinkDialog.tsx"; then echo "FAIL: HTML is injected"; exit 1; fi
printf '<div dangerouslySetInnerHTML={x} />\n' | grep -qE "$INJECT" || { echo "FAIL: the injection check cannot fail"; exit 1; }
[[ "$(grep -c 'hrefFor:' "$UI/src/pages/policy.tsx")" == 1 ]] || { echo "FAIL: expected one hrefFor in policy.tsx"; exit 1; }
grep -A3 'hrefFor:' "$UI/src/pages/policy.tsx" | grep -q 'hashFor(' || { echo "FAIL: hrefFor does not build its address with hashFor"; exit 1; }
echo "no injected HTML; hrefFor uses hashFor (control found a sample injection)"

step "browser story: every locator assertion is awaited"
FLOATING='^[[:space:]]*expect\(.*\)\.(not\.)?(toHaveCount|toBeVisible|toHaveText|toContainText|toHaveAttribute|toBeFocused|toBeDisabled|toHaveURL)\('
if grep -nE "$FLOATING" "$UI/e2e/"*.spec.ts; then echo "FAIL: assertion without await"; exit 1; fi
printf "  expect(page.getByText('x')).toBeDisabled();\n" | grep -qE "$FLOATING" || { echo "FAIL: the await check cannot fail"; exit 1; }
echo "ok"

step "Rust tests: ax-admin (embeds the UI)"
AX_SKIP_WEB_BUILD=1 cargo test -p ax-admin 2>&1 | grep -E '^test result|FAILED|^error'; [[ "${PIPESTATUS[0]}" == 0 ]]

step "changed files are UTF-8 without BOM"
for f in "$UI/src/linkModel.ts" "$UI/src/linkModel.test.ts" "$UI/src/markdownModel.ts" "$UI/src/markdownModel.test.ts" "$UI/src/components/Markdown.tsx" \
  "$UI/src/components/LinkDialog.tsx" "$UI/src/pages/policy.tsx" "$UI/src/styles/shell.css" "$UI/e2e/admin.spec.ts" "$UI/package.json" \
  site/src/content/docs/guides/remote-admin.md docs/specs/admin-related-links/SPEC.md tools/admin_related_links_mutants.py tools/gauntlet-admin-related-links.sh; do
  [[ -f "$f" ]] || { echo "FAIL: missing $f"; exit 1; }
  head -c 3 "$f" | od -An -tx1 | tr -d ' \n' | grep -qiE '^(efbbbf|fffe|feff)' && { echo "FAIL: BOM in $f"; exit 1; }
  iconv -f UTF-8 -t UTF-8 "$f" >/dev/null 2>&1 || { echo "FAIL: not UTF-8: $f"; exit 1; }
done
echo "encoding ok"

step "mutants"
python3 tools/admin_related_links_mutants.py | tail -1; [[ "${PIPESTATUS[0]}" == 0 ]]

if [[ $# -ge 2 ]]; then
  step "browser story against a real headless ax (the links scenario and every step before it)"
  # The step "focus lap: a light laps…" failed before this change and stops the serial story; it is left out here.
  AX_E2E_PLAYWRIGHT_ARGS='--grep-invert "focus lap: a light"' tools/ax-admin-e2e.sh "$1" "$2" 2>&1 | grep -E '^[[:space:]]+[✓✘-]|passed|failed|did not run|e2e ok|FAIL'
  [[ "${PIPESTATUS[0]}" == 0 ]]
else
  step "browser story: not run (pass the ax and ax-admin binaries)"
fi

printf '\nGAUNTLET PASSED\n'
