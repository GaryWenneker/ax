#!/usr/bin/env bash
# Release gates G1-G6 (AX-SPEC-INTELLIGENCE-001 P15 plan decision 8; owner
# decision OD-38 answers 3 and 4). Manual only: no workflow calls it, and it
# deploys nothing, pushes nothing and never reads Pink Gate state.
#
#   scripts/release-gates.sh --run <dir> [--target-dir <dir>] [--skip-build]
#
# <dir> holds the artefacts `ax-bench run --out <dir>` writes and `ax-bench gates --run` reads:
#   run.json          `ax-bench run` output (R05 RunOutput)
#   parity.json       transport parity (R06 ParityReport)
#   overhead.json     disabled-mode A/B summaries (R06 AbSummary list)
#   leakage.json      leakage counts (arms and transports, R07)
#   memory-bench.json new memory-bench results (written here when missing)
#   tests.json        per-target test results (written here)
# Missing artefacts are NOT_MEASURED, which blocks a blocking gate.
#
# Each listed test target runs on its own (`cargo test -p <crate> --test
# <name>`) with the CI feature sets: plain (replication) and, for ax-mcp and
# ax-cli, intelligence as well. The three tests that only fail as root are
# skipped everywhere. OD-34: at least 45 GB free at the start and 30 GB
# before each step; test binaries are pruned after each step.
#
# Optional environment: AX_GATES_LEARNED_HOME (the home whose
# .ax/learned-memory G6 inspects; default: the caller's AX home),
# AX_GATES_CASES (the case file of the run's split, for accuracy).
#
# Exit code: that of `ax-bench gates` (0 nothing blocks, 1 a gate blocks,
# 2 error); 2 when the script itself cannot start.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
run_dir=""
target_dir="${CARGO_TARGET_DIR:-$root/target}"
skip_build=0

usage() {
  sed -n '2,30p' "$0" | sed 's/^# \{0,1\}//'
}

while [ $# -gt 0 ]; do
  case "$1" in
    --run)
      [ $# -ge 2 ] || { echo "--run needs a directory" >&2; exit 2; }
      run_dir="$2"; shift 2 ;;
    --target-dir)
      [ $# -ge 2 ] || { echo "--target-dir needs a directory" >&2; exit 2; }
      target_dir="$2"; shift 2 ;;
    --skip-build)
      skip_build=1; shift ;;
    -h|--help)
      usage; exit 0 ;;
    *)
      echo "unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
done

if [ -z "$run_dir" ]; then
  echo "--run <dir> is required" >&2
  exit 2
fi
mkdir -p "$run_dir" "$target_dir"
run_dir="$(cd "$run_dir" && pwd)"
target_dir="$(cd "$target_dir" && pwd)"
logs="$run_dir/logs"
mkdir -p "$logs"

# The build environment. HOME and AX_HOME_DIR are isolated under the target
# directory; cargo and rustup keep the caller's homes.
orig_home="${HOME:-}"
learned_home="${AX_GATES_LEARNED_HOME:-${AX_HOME_DIR:-$orig_home}}"
export CARGO_TARGET_DIR="$target_dir"
export CARGO_INCREMENTAL=0
export AX_SKIP_WEB_BUILD=1
export CARGO_HOME="${CARGO_HOME:-$orig_home/.cargo}"
export RUSTUP_HOME="${RUSTUP_HOME:-$orig_home/.rustup}"
gates_home="$CARGO_TARGET_DIR/release-gates-home"
mkdir -p "$gates_home"
export HOME="$gates_home"
export AX_HOME_DIR="$gates_home"

# OD-34 disk rule.
free_gb() { df -BG --output=avail / | tail -1 | tr -dc 0-9; }
prune_tests() {
  local profile
  for profile in debug release; do
    find "$CARGO_TARGET_DIR/$profile/deps" -maxdepth 1 -type f -executable -size +20M -delete 2>/dev/null || true
    rm -rf "$CARGO_TARGET_DIR/$profile/examples"
  done
}
disk_guard() {
  local need=${1:-45} f
  f=$(free_gb)
  if [ "$f" -lt "$need" ]; then
    prune_tests
    f=$(free_gb)
  fi
  if [ "$f" -lt "$need" ]; then
    echo "DISK GUARD: only ${f}G free, need ${need}G; not building" >&2
    return 1
  fi
  echo "disk guard ok: ${f}G free"
}

# Tests that fail only when run as root (they rely on unreadable files).
ROOT_ONLY_SKIPS=(
  --skip s7_unreadable_files_and_folders_keep_their_memories
  --skip a_policy_file_that_cannot_be_removed_is_named
  --skip a_hook_that_cannot_be_cleaned_keeps_the_ax_directory
)

# <crate> <target> <feature sets>: the targets gates-v1.json names.
TARGETS=(
  "ax-mcp parity_matrix plain,intelligence"
  "ax-mcp one_registry plain,intelligence"
  "ax-mcp rest_tools plain,intelligence"
  "ax-mcp instructions_transports plain,intelligence"
  "ax-cli parity_cli plain,intelligence"
  "ax-cli capabilities_cli plain,intelligence"
  "ax-cli error_exit_codes plain,intelligence"
  "ax-cli seeding_cli plain,intelligence"
  "ax-cli p05_selective_seeding plain,intelligence"
  "ax-policy instructions_validation plain"
  "ax-policy p05_seeding_scenarios plain"
  "ax-mcp p14_isolation plain,intelligence"
  "ax-mcp p14_transfer plain,intelligence"
  "ax-knowledge p14_deletion plain"
  "ax-knowledge p14_replication_sources plain"
  "ax-knowledge p14_offline_import plain"
  "ax-training p14_artifacts plain"
  "ax-cli p14_replication plain,intelligence"
)

# The feature flags of one crate under one CI feature set. CI runs the
# workspace with `--no-default-features --features ax-cli/replication` and
# ax-mcp and ax-cli with `ax-cli/replication ax-cli/intelligence`; a single
# package run names the same features on that package.
FEATURES=()
features_for() {
  case "$1:$2" in
    ax-cli:plain) FEATURES=(--no-default-features --features ax-cli/replication) ;;
    ax-cli:intelligence) FEATURES=(--no-default-features --features "ax-cli/replication ax-cli/intelligence") ;;
    ax-mcp:plain) FEATURES=(--no-default-features --features ax-mcp/replication) ;;
    ax-mcp:intelligence) FEATURES=(--no-default-features --features "ax-mcp/replication ax-mcp/intelligence") ;;
    *:plain) FEATURES=() ;;
    *) echo "no feature set $2 for $1" >&2; return 1 ;;
  esac
}

results_file="$run_dir/tests.jsonl"

# record <key> <crate> <target> <set> <exit code> <log>
record() {
  local lines passed failed ignored
  read -r lines passed failed ignored < <(awk '
    /^test result:/ {
      n++
      for (i = 1; i < NF; i++) {
        if ($(i + 1) ~ /^passed;?$/) p += $i
        if ($(i + 1) ~ /^failed;?$/) f += $i
        if ($(i + 1) ~ /^ignored;?$/) g += $i
      }
    }
    END { printf "%d %d %d %d\n", n, p, f, g }' "$6")
  printf '{"key":"%s","crate":"%s","target":"%s","feature_set":"%s","exit_code":%d,"passed":%d,"failed":%d,"ignored":%d,"result_lines":%d}\n' \
    "$1" "$2" "$3" "$4" "$5" "$passed" "$failed" "$ignored" "$lines" >>"$results_file"
  echo "$1 [$4]: exit $5, $passed passed, $failed failed, $ignored ignored"
}

# step <key> <crate> <target> <set> <cargo args...> -- <harness args...>
step() {
  local key=$1 krate=$2 target=$3 set=$4
  shift 4
  local cargo_args=() harness_args=()
  while [ $# -gt 0 ] && [ "$1" != "--" ]; do
    cargo_args+=("$1"); shift
  done
  if [ $# -gt 0 ]; then
    shift
  fi
  harness_args=("$@")
  if ! disk_guard 30; then
    echo "$key [$set]: not run (disk guard); it stays NOT_MEASURED" >&2
    return 0
  fi
  local log="$logs/$key.$set.log" code=0
  (cd "$root" && cargo test --locked "${cargo_args[@]}" -- ${harness_args[@]+"${harness_args[@]}"}) >"$log" 2>&1 || code=$?
  record "$key" "$krate" "$target" "$set" "$code" "$log"
  prune_tests
}

if [ "$skip_build" -eq 0 ]; then
  disk_guard 45 || exit 2
  : >"$results_file"

  for entry in "${TARGETS[@]}"; do
    read -r krate target sets <<<"$entry"
    IFS=',' read -r -a set_list <<<"$sets"
    for set in "${set_list[@]}"; do
      features_for "$krate" "$set"
      step "tests.$krate.$target" "$krate" "$target" "$set" \
        -p "$krate" --test "$target" ${FEATURES[@]+"${FEATURES[@]}"} -- "${ROOT_ONLY_SKIPS[@]}"
    done
  done

  # G4: the combined build's tests, as CI runs them.
  step "tests.combined.plain" workspace combined plain \
    --workspace --exclude ax-web --exclude ax-desktop-client \
    --no-default-features --features ax-cli/replication -- "${ROOT_ONLY_SKIPS[@]}"
  step "tests.combined.intelligence" ax-mcp+ax-cli combined intelligence \
    -p ax-mcp -p ax-cli --no-default-features \
    --features "ax-cli/replication ax-cli/intelligence" -- "${ROOT_ONLY_SKIPS[@]}"

  # G4: the brain_scale budget at 100k rows (release, ignored by default).
  step "tests.ax-memory.brain_scale_100k" ax-memory brain_scale plain \
    --release -p ax-memory --test brain_scale -- \
    --ignored --exact cue_and_archive_search_stay_inside_budget_at_100k_rows

  # tests.json from the recorded runs.
  {
    printf '{"schema_version":1,"results":['
    sep=""
    while IFS= read -r line; do
      printf '%s%s' "$sep" "$line"
      sep=","
    done <"$results_file"
    printf ']}\n'
  } >"$run_dir/tests.json"

  # G4: the new memory-bench results, unless the measurement already wrote them.
  if [ ! -f "$run_dir/memory-bench.json" ]; then
    if disk_guard 30; then
      commit="$(git -C "$root" rev-parse HEAD)"
      dirty=false
      if [ -n "$(git -C "$root" status --porcelain)" ]; then
        dirty=true
      fi
      (cd "$root" && AX_MEMORY_BENCH_COMMIT="$commit" AX_MEMORY_BENCH_DIRTY="$dirty" \
        AX_MEMORY_BENCH_OUT="$run_dir/memory-bench.json" \
        cargo test --locked -p ax-memory --test memory_bench -- \
        --ignored --test-threads=1 write_coding_baseline) >"$logs/memory-bench.log" 2>&1 ||
        echo "memory-bench failed (see $logs/memory-bench.log); G4 per-question check stays NOT_MEASURED" >&2
      prune_tests
    else
      echo "memory-bench: not run (disk guard); it stays NOT_MEASURED" >&2
    fi
  fi

  # The gate evaluator.
  disk_guard 30 || exit 2
  (cd "$root" && cargo build --locked --release -p ax-bench) >"$logs/ax-bench-build.log" 2>&1 || {
    echo "building ax-bench failed (see $logs/ax-bench-build.log)" >&2
    exit 2
  }
fi

bench=""
for candidate in "$CARGO_TARGET_DIR/release/ax-bench" "$CARGO_TARGET_DIR/debug/ax-bench"; do
  if [ -x "$candidate" ]; then
    bench="$candidate"
    break
  fi
done
if [ -z "$bench" ]; then
  echo "no ax-bench binary under $CARGO_TARGET_DIR (build it, or drop --skip-build)" >&2
  exit 2
fi

gate_args=(
  gates
  --gates "$root/benchmarks/intelligence/gates-v1.json"
  --run "$run_dir"
  --p01-memory-bench "$root/benchmarks/memory/results/db04d5bb50c5fa16f03ca9a71d109c6cf466bdcb.json"
  --learned-home "$learned_home"
)
if [ -n "${AX_GATES_CASES:-}" ]; then
  gate_args+=(--cases "$AX_GATES_CASES")
fi

set +e
(cd "$root" && "$bench" "${gate_args[@]}")
code=$?
set -e
exit "$code"
