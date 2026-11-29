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

step "format"
cargo fmt "${CRATES[@]}" -- --check \
  crates/ax-usage/src/advice.rs crates/ax-usage/src/budget.rs crates/ax-usage/src/cost_report.rs \
  crates/ax-usage/src/savings.rs crates/ax-usage/src/lib.rs crates/ax-pi/src/report.rs \
  crates/ax-pi/src/integration.rs crates/ax-pi/src/lib.rs crates/ax-pi/tests/read_guard_ids.rs \
  crates/ax-mcp/src/tools.rs crates/ax-mcp/src/remote/server.rs \
  crates/ax-cli/src/main.rs crates/ax-cli/src/commands/budget_cmd.rs crates/ax-cli/src/commands/agent.rs

step "clippy, warnings are errors"
cargo clippy "${CRATES[@]}" --all-targets -- -D warnings

step "rust tests"
cargo test "${CRATES[@]}"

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

printf '\nGAUNTLET PASSED\n'
