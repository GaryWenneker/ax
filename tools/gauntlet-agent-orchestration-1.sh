#!/usr/bin/env bash
# Gauntlet for slice 1 of agent orchestration (docs/specs/agent-orchestration/SPEC-1.md).
# Every layer must pass; the script stops at the first failure.
#
#   tools/gauntlet-agent-orchestration-1.sh            all layers (mutation takes minutes)
#   MUTANTS=0 tools/gauntlet-agent-orchestration-1.sh  without mutation; exits 2, never 0
set -euo pipefail

cd "$(dirname "$0")/.."
BASE="${BASE:-main}"
CRATE=crates/ax-orchestrator
OUT="${OUT:-$(mktemp -d)}"
step() { printf '\n== %s\n' "$1"; }

step "tool versions"
cargo --version
cargo mutants --version
cargo llvm-cov --version
git rev-parse HEAD

step "scope: only the files of this slice changed"
# Runs before any build: the workspace build rewrites crates/ax-web/web-ui/dist.
allowed='^(Cargo\.toml|Cargo\.lock|crates/ax-orchestrator/|tools/gauntlet-agent-orchestration-1\.sh$|docs/specs/agent-orchestration/)'
outside() { grep -Ev "$allowed" || true; }
# Control: a path outside the slice must be reported.
[ "$(printf 'crates/ax-db/src/lib.rs\n' | outside)" = "crates/ax-db/src/lib.rs" ] \
  || { echo "scope check cannot fail: broken"; exit 1; }
changed="$( { git diff --name-only "$BASE"...HEAD; git status --porcelain | cut -c4-; } | sort -u)"
strays="$(printf '%s\n' "$changed" | outside)"
[ -z "$strays" ] || { echo "changed outside the slice:"; echo "$strays"; exit 1; }
git diff --quiet "$BASE"...HEAD -- crates/ax-db/src/migrations.rs
echo "ok"

step "tests"
cargo test -p ax-orchestrator

step "workspace still builds"
cargo check --workspace
# The scope step proved this folder clean, so what the build wrote there is build output.
git checkout -- crates/ax-web/web-ui/dist
git clean -fdq crates/ax-web/web-ui/dist

step "lint"
cargo clippy -p ax-orchestrator --tests -- -D warnings

step "format"
cargo fmt -p ax-orchestrator -- --check

step "changed-line coverage (100%)"
cargo llvm-cov -p ax-orchestrator --lcov --output-path "$OUT/orch.lcov"
python3 scripts/changed-line-coverage.py "$BASE" "$OUT/orch.lcov" --fail-under 100 \
  --no-code "$CRATE/src/lib.rs" "$CRATE/src"

step "stress: 16 writers, 20 repetitions"
for run in $(seq 1 20); do
  cargo test -q -p ax-orchestrator --test registry sixteen_concurrent_saves >/dev/null
done
echo "20 of 20 passed"

step "nothing is started: no spawn, thread or process in the crate"
starts() { grep -rnE 'tokio::spawn|thread::spawn|Command::new|spawn_blocking' "$1" || true; }
control="$OUT/control.rs"
echo 'fn f() { tokio::spawn(async {}); }' > "$control"
[ -n "$(starts "$control")" ] || { echo "start check cannot fail: broken"; exit 1; }
found="$(starts "$CRATE/src")"
[ -z "$found" ] || { echo "$found"; exit 1; }
echo "ok"

step "supply chain"
cargo audit

if [ "${MUTANTS:-1}" = "0" ]; then
  echo
  echo "INCOMPLETE: mutation layers were not run (MUTANTS=0)."
  exit 2
fi

step "mutation: whole crate, all tests"
cargo mutants -p ax-orchestrator -j 4 --no-shuffle -o "$OUT/mutants-all"

step "mutation: narrowing and merge against the property tests alone"
cargo mutants -p ax-orchestrator -j 4 --no-shuffle -o "$OUT/mutants-properties" \
  -f "$CRATE/src/narrow.rs" -f "$CRATE/src/resolve.rs" -- --test properties

echo
echo "GAUNTLET PASSED at $(git rev-parse --short HEAD); reports in $OUT"
