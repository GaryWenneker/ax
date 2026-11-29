#!/bin/sh
# Every check of docs/specs/ax-intelligence/SPEC.md, in one run.
#
#   sh docs/specs/ax-intelligence/gauntlet.sh
#
# Builds (debug) into target-intelligence, a folder of its own. Delete it
# afterwards:  rm -rf target-intelligence
# Stops at the first layer that fails. Calls no provider and opens no socket
# except to listeners it starts on this machine.
set -eu
cd "$(dirname "$0")/../../.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target-intelligence}"
here=docs/specs/ax-intelligence
# The headless feature set of this checkout, with and without the layer.
BASE="${AX_HEADLESS_FEATURES:-minimal-grammars mimalloc replication}"
WITH="$BASE intelligence"

step() { printf '\n== %s\n' "$*"; }

step "source state"
git rev-parse HEAD
git status --short | wc -l | sed 's/^ */files changed against HEAD: /'
rustc --version
cargo --version

step "old ax is not written (must not change against the merge base)"
base="$(git merge-base HEAD "${AX_BASE_REF:-feat/headless-replication}")"
changed="$(git diff --name-only "$base" HEAD -- crates/ax-web crates/ax-desktop-client crates/ax-reasoning crates/ax-db/src/migrations.rs crates/ax-db/src/replication.rs crates/ax-usage/src/replication.rs)"
[ -z "$changed" ] || { echo "FAIL: changed: $changed" >&2; exit 1; }
echo "ok: none changed"

step "A1: the dependency tree without the feature has no ax-intelligence"
if cargo tree --offline -p ax-cli --no-default-features --features "$BASE" | grep -q "ax-intelligence"; then
  echo "FAIL: ax-intelligence is linked without the feature" >&2; exit 1
fi
cargo tree --offline -p ax-cli --no-default-features --features "$WITH" | grep -q "ax-intelligence" \
  || { echo "FAIL: ax-intelligence is missing with the feature" >&2; exit 1; }
echo "ok"

step "D14: no dependency new to the workspace"
new="$(git diff "$base" HEAD -- Cargo.lock | grep '^+name = ' | grep -v '"ax-intelligence"' || true)"
[ -z "$new" ] || { echo "FAIL: new packages in Cargo.lock: $new" >&2; exit 1; }
echo "ok"

step "C3: no model name is compiled into the crate (negative control first)"
pattern='gpt-[0-9]|claude-(opus|sonnet|haiku|fable)|gemini-[0-9]|llama[0-9]|mistral-(large|small)|deepseek-(chat|reasoner)|grok-[0-9]'
printf 'let model = "gpt-4o";\n' | grep -Eq "$pattern" || { echo "FAIL: the gate does not catch a known model name" >&2; exit 1; }
if grep -REn "$pattern" crates/ax-intelligence/src; then
  echo "FAIL: a model name is compiled in" >&2; exit 1
fi
echo "ok"

step "J1: the holdout part is read in one place only"
uses="$(grep -Rn "holdout_for_final" crates/ax-intelligence/src crates/ax-cli/src crates/ax-mcp/src | grep -v "pub fn holdout_for_final" | grep -vc "^crates/ax-intelligence/src/evaluation.rs" || true)"
[ "$uses" = "1" ] || { echo "FAIL: holdout_for_final is used in $uses places outside its definition" >&2; exit 1; }
echo "ok"

step "ax-intelligence: whole suite, stress at 100 rounds"
AX_INTELLIGENCE_STRESS_ROUNDS=100 cargo test --offline -p ax-intelligence

step "ax-intelligence: clippy, warnings denied"
cargo clippy --offline -p ax-intelligence --all-targets -- -D warnings

step "ax-cli headless with the feature: the command through the real binary"
cargo test --offline -p ax-cli --no-default-features --features "$WITH" --test intelligence_cli

step "D5: canary scan, on the binary the step above built with the feature"
sh "$here/canary-scan.sh"

step "ax-cli headless without the feature: the command is absent (A1)"
cargo test --offline -p ax-cli --no-default-features --features "$BASE" --test intelligence_cli

step "ax-mcp with the feature: tool, catalog size (K2), remote admin, REST (K3)"
cargo test --offline -p ax-mcp --features intelligence --test new_tools_smoke --test catalog_payload_size --test remote_admin --test remote_intelligence
cargo clippy --offline --no-deps -p ax-mcp --features intelligence --all-targets -- -D warnings

step "ax-mcp without the feature: unchanged"
cargo test --offline -p ax-mcp --test new_tools_smoke --test catalog_payload_size --test remote_admin

step "mutants"
python3 "$here/mutants.py"

printf '\ngauntlet: every layer passed\n'
