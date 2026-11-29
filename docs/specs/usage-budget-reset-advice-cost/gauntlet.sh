#!/usr/bin/env bash
# Reruns every gauntlet layer for the Usage page change. Any failing layer stops the run.
#   bash docs/specs/usage-budget-reset-advice-cost/gauntlet.sh
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
HERE=docs/specs/usage-budget-reset-advice-cost
CRATES=(-p ax-usage -p ax-pi -p ax-mcp -p ax-cli)

step() { printf '\n=== %s ===\n' "$1"; }

step "source state"
git rev-parse HEAD
git status --short | grep -v node_modules || true
rustc --version; cargo --version; node --version

step "format: the changed Rust files (other files in these crates have older drift, listed as the baseline)"
CHANGED_RUST=(
  crates/ax-usage/src/advice.rs crates/ax-usage/src/budget.rs crates/ax-usage/src/cost_report.rs
  crates/ax-usage/src/savings.rs crates/ax-usage/src/lib.rs crates/ax-pi/src/report.rs
  crates/ax-pi/src/integration.rs crates/ax-pi/src/lib.rs crates/ax-pi/tests/read_guard_ids.rs
  crates/ax-mcp/src/tools.rs crates/ax-mcp/src/remote/server.rs
  crates/ax-cli/src/main.rs crates/ax-cli/src/commands/budget_cmd.rs crates/ax-cli/src/commands/agent.rs
)
fmt_status=0
cargo fmt "${CRATES[@]}" -- --check > "${TMPDIR:-/tmp}/ax-usage-fmt.$$" 2>&1 || fmt_status=$?
# rustfmt exits 0 when clean and 1 when it found differences; anything else is a failure of the check itself.
if [ "$fmt_status" -ne 0 ] && [ "$fmt_status" -ne 1 ]; then cat "${TMPDIR:-/tmp}/ax-usage-fmt.$$"; echo "cargo fmt failed with $fmt_status"; exit 1; fi
echo "baseline, files with drift that this change did not touch:"
grep -E "^Diff in " "${TMPDIR:-/tmp}/ax-usage-fmt.$$" | sed -E 's/^Diff in (.*):[0-9]+:$/\1/' | sort -u | sed "s|$PWD/||" || true
for file in "${CHANGED_RUST[@]}"; do
  [ -f "$file" ] || { echo "missing $file"; exit 1; }
  if grep -Fq "Diff in $PWD/$file:" "${TMPDIR:-/tmp}/ax-usage-fmt.$$"; then echo "not formatted: $file"; exit 1; fi
done
rm -f "${TMPDIR:-/tmp}/ax-usage-fmt.$$"
echo "changed Rust files are formatted: ${#CHANGED_RUST[@]}"

step "clippy, warnings are errors"
cargo clippy "${CRATES[@]}" --all-targets -- -D warnings

step "rust tests"
# Four test threads: these crates have wall-clock tests (daemon stop, preflight
# comparison) that fail on a machine that is busy with other builds.
# An empty usage database of its own: `neural_preflight::absent_and_disabled_preflights_match`
# compares two preflights that each print the live budget percentage of ~/.ax/usage.db,
# and that number moves while other agents on the machine are spending.
USAGE_SANDBOX="$(mktemp -d)"
AX_USAGE_DB="$USAGE_SANDBOX/usage.db" cargo test "${CRATES[@]}" -- --test-threads=4
rm -rf "$USAGE_SANDBOX"

step "rust tests again, shuffled order is not available on stable: second run for flakes"
cargo test -p ax-usage -p ax-pi --lib -- reset_tests usage_tests advice

step "web-ui tests"
(cd crates/ax-admin/web-ui && npm test)

step "web-ui types"
(cd crates/ax-admin/web-ui && npm run typecheck)

step "web-ui build"
(cd crates/ax-admin/web-ui && npm run build)

step "mutants: negative control must fail"
if bash "$HERE/mutants.sh" --control; then
  echo "the mutation runner passed a mutant that changes nothing"; exit 1
fi

step "mutants"
bash "$HERE/mutants.sh"

step "changed-line coverage, fails under 90%"
bash "$HERE/coverage.sh"

printf '\nGAUNTLET PASSED\n'
