#!/usr/bin/env bash
# Release gates G1-G6 (AX-SPEC-INTELLIGENCE-001 P15 plan decision 8; owner
# decision OD-38 answers 3 and 4). Manual only: no workflow calls it, and it
# deploys nothing, pushes nothing and never reads Pink Gate state.
#
#   scripts/release-gates.sh --run <dir> [--target-dir <dir>] [--skip-build]
#                            [--cases <file>] [--commit <sha>] [--i-know]
#
# <dir> holds the artefacts `ax-bench run --out <dir>` writes and `ax-bench gates --run` reads:
#   run.json          `ax-bench run` output (R05 RunOutput)
#   parity.json       transport parity (R06 ParityReport)
#   overhead.json     disabled-mode A/B summaries (R06 AbSummary list, with
#                     its commit, build commit and dirty flag)
#   leakage.json      leakage counts (arms and transports, R07)
#   memory-bench.json new memory-bench results (written here when missing)
#   tests.json        per-target test results (written here)
# Missing artefacts are NOT_MEASURED, which blocks a blocking gate.
#
# Each listed test target runs on its own (`cargo test -p <crate> --test
# <name>`) with the CI feature sets: plain (replication) and, for ax-mcp and
# ax-cli, intelligence as well. A step the disk guard stops is recorded as
# not run, so its key is NOT_MEASURED whatever the other feature set did.
# The three tests that only fail as root are skipped only when the script
# runs as root (`id -u` 0), and tests.json lists them. OD-34: at least
# 45 GB free at the start and 30 GB before each step, measured on the
# filesystem of the target directory (no number: refused); test binaries
# are pruned after each step, inside the target directory only.
#
# --target-dir is checked before it is created: never `/`, $HOME or a
# path inside the git work tree other than one under a directory named
# `target` (no flag accepts those); otherwise it must end in `target` or
# contain `ax-bench`, and --i-know accepts another directory. --commit
# names the commit under test and must be HEAD (another commit exits 2:
# the tests and the memory bench run on HEAD); `ax-bench gates` refuses any
# artefact of another commit, of a dirty tree, or made by an ax-bench
# built from another commit. Build ax-bench for `ax-bench run` with
# AX_BENCH_BUILD_COMMIT="$(git rev-parse HEAD)" on a clean tree, as this
# script builds it for the gates; without it its artefacts are
# NOT_MEASURED. --cases <file>
# is the case file of the run's split, for accuracy (AX_GATES_CASES works
# too); the held-out file also needs AX_BENCH_HELDOUT=1 in the environment,
# because ax-bench reads it only through its held-out guard.
#
# Optional environment: AX_GATES_LEARNED_HOME (the home whose
# .ax/learned-memory G6 inspects; default: the caller's AX home; with no
# HOME and no AX_HOME_DIR G6 is NOT_MEASURED, never a pass).
#
# Isolation: HOME, AX_HOME_DIR, USERPROFILE and every XDG_* directory point
# inside the target directory; every AX_* variable of the caller is unset
# (an allow-list: only the ones this script sets remain, and
# AX_BENCH_HELDOUT is passed to `ax-bench gates` alone); telemetry,
# the update check, the watchdog and the IDE panel are off (the
# repository's test-isolation rule).
#
# Exit code: that of `ax-bench gates` (0 nothing blocks, 1 a gate blocks,
# 2 error); 2 when the script itself cannot start.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
run_dir=""
target_dir="${CARGO_TARGET_DIR:-$root/target}"
skip_build=0
cases_file="${AX_GATES_CASES:-}"
commit_arg=""
i_know=0

usage() {
  # The header comment, up to the first line that is not a comment.
  awk 'NR == 1 { next } /^#/ { sub(/^# ?/, ""); print; next } { exit }' "$0"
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
    --cases)
      [ $# -ge 2 ] || { echo "--cases needs a file" >&2; exit 2; }
      cases_file="$2"; shift 2 ;;
    --commit)
      [ $# -ge 2 ] || { echo "--commit needs a commit id" >&2; exit 2; }
      commit_arg="$2"; shift 2 ;;
    --i-know)
      i_know=1; shift ;;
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
# The commit under test (S09).
head_commit="$(git -C "$root" rev-parse HEAD 2>/dev/null || true)"
commit="${commit_arg:-$head_commit}"
if [ -z "$commit" ]; then
  echo "no commit under test: pass --commit, or run inside a git work tree" >&2
  exit 2
fi
# C01a-F03: the tests and the memory bench run on HEAD, so another commit
# is an error, never a warning.
if [ -n "$commit_arg" ]; then
  resolved="$(git -C "$root" rev-parse --verify --quiet "$commit_arg^{commit}" 2>/dev/null || true)"
  if [ -z "$resolved" ] || [ "$resolved" != "$head_commit" ]; then
    echo "--commit $commit_arg is not HEAD ($head_commit); check out that commit first" >&2
    exit 2
  fi
  commit="$resolved"
fi
# F10: the same dirty rule as ax-bench (`env::git_dirty_in`): tracked files only.
dirty=false
if [ -n "$(git -C "$root" status --porcelain --untracked-files=no 2>/dev/null)" ]; then
  dirty=true
fi

# S12, F06, C01a-F11: the target directory must be a build directory,
# checked before anything is created.
orig_home="${HOME:-}"
target_dir="$(realpath -m -- "$target_dir")"
home_real=""
if [ -n "$orig_home" ] && [ -d "$orig_home" ]; then
  home_real="$(cd "$orig_home" && pwd -P)"
fi
if [ "$target_dir" = "/" ] || { [ -n "$home_real" ] && [ "$target_dir" = "$home_real" ]; }; then
  echo "refusing --target-dir $target_dir: it is / or \$HOME" >&2
  exit 2
fi
# The source tree: any path inside the git work tree, unless one of its
# components below the work tree is a directory named `target`.
work_tree="$(git -C "$root" rev-parse --show-toplevel 2>/dev/null || true)"
if [ -n "$work_tree" ]; then
  work_tree="$(realpath -m -- "$work_tree")"
  case "$target_dir/" in
    "$work_tree"/*)
      inside="${target_dir#"$work_tree"}"
      case "$inside/" in
        */target/*) ;;
        *)
          echo "refusing --target-dir $target_dir: it is inside the source tree $work_tree and not under a directory named 'target'" >&2
          exit 2 ;;
      esac ;;
  esac
fi
case "$target_dir" in
  */target|*ax-bench*) ;;
  *)
    if [ "$i_know" -ne 1 ]; then
      echo "refusing --target-dir $target_dir: it neither ends in 'target' nor contains 'ax-bench' (pass --i-know to accept it)" >&2
      exit 2
    fi ;;
esac
mkdir -p "$run_dir" "$target_dir"
run_dir="$(cd "$run_dir" && pwd)"
target_dir="$(cd "$target_dir" && pwd -P)"
logs="$run_dir/logs"
mkdir -p "$logs"

# The build environment. HOME, AX_HOME_DIR, USERPROFILE and the XDG
# directories are isolated under the target directory; cargo and rustup
# keep the caller's homes.
learned_home="${AX_GATES_LEARNED_HOME:-${AX_HOME_DIR:-$orig_home}}"
heldout="${AX_BENCH_HELDOUT:-}"
if [ -z "$learned_home" ]; then
  # S13: no home at all. A relative path is refused by the G6 scan, so G6
  # is NOT_MEASURED; an empty value would fall back to the isolated home
  # and pass vacuously.
  learned_home="no-learned-home-given"
fi
export CARGO_TARGET_DIR="$target_dir"
export CARGO_INCREMENTAL=0
export CARGO_HOME="${CARGO_HOME:-$orig_home/.cargo}"
export RUSTUP_HOME="${RUSTUP_HOME:-$orig_home/.rustup}"
gates_home="$CARGO_TARGET_DIR/release-gates-home"
mkdir -p "$gates_home"
chmod 700 "$gates_home"

# S11, C01a-F07: an allow-list. Every AX_* variable and every XDG
# directory of the caller is unset; the script sets the ones it needs
# below. AX_BENCH_HELDOUT is kept aside for `ax-bench gates` alone.
while IFS= read -r name; do
  unset "$name"
done < <(compgen -e | grep -E '^(AX_|XDG_)' || true)
export HOME="$gates_home"
export AX_HOME_DIR="$gates_home"
# USERPROFILE is the Windows home; set on Linux it reaches the trainer, whose
# Linux allow-list test does not expect it (CI never sets it there).
case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*) export USERPROFILE="$gates_home" ;;
esac
export AX_SKIP_WEB_BUILD=1
export XDG_CONFIG_HOME="$gates_home/.config"
export XDG_DATA_HOME="$gates_home/.local/share"
export XDG_CACHE_HOME="$gates_home/.cache"
export XDG_STATE_HOME="$gates_home/.local/state"
# No AX_GLOBAL_DB or AX_USAGE_DB: they would override the machine stores of
# every test that isolates its own home, which CI never does (combined build).
# S08: the repository's test-isolation flags.
export AX_TELEMETRY=0
export AX_NO_UPDATE_CHECK=1
export AX_NO_WATCHDOG=1
export AX_NO_IDE_PANEL=1
export NO_COLOR=1

# OD-34 disk rule, on the filesystem that holds the target directory.
free_gb() { df -BG --output=avail "$target_dir" 2>/dev/null | tail -1 | tr -dc 0-9; }
prune_tests() {
  local profile
  # Confined to the validated target directory.
  [ "$CARGO_TARGET_DIR" = "$target_dir" ] || return 0
  for profile in debug release; do
    find "$target_dir/$profile/deps" -maxdepth 1 -type f -executable -size +20M -delete 2>/dev/null || true
    rm -rf "${target_dir:?}/$profile/examples"
  done
}
disk_guard() {
  local need=${1:-45} f
  f=$(free_gb)
  if [ -z "$f" ]; then
    echo "DISK GUARD: could not measure the free space of $target_dir; not building" >&2
    return 1
  fi
  if [ "$f" -lt "$need" ]; then
    prune_tests
    f=$(free_gb)
    if [ -z "$f" ]; then
      echo "DISK GUARD: could not measure the free space of $target_dir; not building" >&2
      return 1
    fi
  fi
  if [ "$f" -lt "$need" ]; then
    echo "DISK GUARD: only ${f}G free on $target_dir, need ${need}G; not building" >&2
    return 1
  fi
  echo "disk guard ok: ${f}G free on $target_dir"
}

# F07: tests that fail only when run as root (they rely on unreadable
# files); skipped only as root, and listed in tests.json.
ROOT_ONLY_TESTS=(
  s7_unreadable_files_and_folders_keep_their_memories
  a_policy_file_that_cannot_be_removed_is_named
  a_hook_that_cannot_be_cleaned_keeps_the_ax_directory
)
ROOT_ONLY_SKIPS=()
run_as_root=false
if [ "$(id -u)" -eq 0 ]; then
  run_as_root=true
  for t in "${ROOT_ONLY_TESTS[@]}"; do
    ROOT_ONLY_SKIPS+=(--skip "$t")
  done
fi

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
    # ax-mcp with orchestration, as its default build and CI's ax-mcp job:
    # one_registry exists only with that module, and an empty target is not
    # a measurement.
    ax-mcp:plain) FEATURES=(--no-default-features --features "ax-mcp/replication ax-mcp/orchestration") ;;
    ax-mcp:intelligence) FEATURES=(--no-default-features --features "ax-mcp/replication ax-mcp/orchestration ax-mcp/intelligence") ;;
    *:plain) FEATURES=() ;;
    *) echo "no feature set $2 for $1" >&2; return 1 ;;
  esac
}

results_file="$run_dir/tests.jsonl"

# A comma list as a JSON array of strings: plain,intelligence -> ["plain","intelligence"].
json_list() {
  local out="" sep="" item
  local -a items=()
  IFS=',' read -r -a items <<<"$1"
  for item in ${items[@]+"${items[@]}"}; do
    out="$out$sep\"$item\""
    sep=","
  done
  printf '[%s]' "$out"
}

# record_not_run <key> <crate> <target> <set> <expected sets>: the disk
# guard stopped the step (S02); the key is NOT_MEASURED.
record_not_run() {
  printf '{"key":"%s","crate":"%s","target":"%s","feature_set":"%s","exit_code":-1,"passed":0,"failed":0,"ignored":0,"result_lines":0,"not_run":true,"expected_feature_sets":%s}\n' \
    "$1" "$2" "$3" "$4" "$(json_list "$5")" >>"$results_file"
}

# record <key> <crate> <target> <set> <exit code> <log> <expected sets>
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
  printf '{"key":"%s","crate":"%s","target":"%s","feature_set":"%s","exit_code":%d,"passed":%d,"failed":%d,"ignored":%d,"result_lines":%d,"not_run":false,"expected_feature_sets":%s}\n' \
    "$1" "$2" "$3" "$4" "$5" "$passed" "$failed" "$ignored" "$lines" "$(json_list "$7")" >>"$results_file"
  echo "$1 [$4]: exit $5, $passed passed, $failed failed, $ignored ignored"
}

# step <key> <crate> <target> <set> <expected sets> <cargo args...> -- <harness args...>
step() {
  local key=$1 krate=$2 target=$3 set=$4 expected=$5
  shift 5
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
    record_not_run "$key" "$krate" "$target" "$set" "$expected"
    return 0
  fi
  local log="$logs/$key.$set.log" code=0
  # The test suites own their telemetry switch: AX_TELEMETRY=0 would force
  # it off and break the tests that turn it on (CI never sets it). A closed
  # local endpoint keeps any send on this machine.
  (cd "$root" && env -u AX_TELEMETRY AX_TELEMETRY_ENDPOINT=http://127.0.0.1:9/ cargo test --locked "${cargo_args[@]}" -- ${harness_args[@]+"${harness_args[@]}"}) >"$log" 2>&1 || code=$?
  record "$key" "$krate" "$target" "$set" "$code" "$log" "$expected"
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
      step "tests.$krate.$target" "$krate" "$target" "$set" "$sets" \
        -p "$krate" --test "$target" ${FEATURES[@]+"${FEATURES[@]}"} -- ${ROOT_ONLY_SKIPS[@]+"${ROOT_ONLY_SKIPS[@]}"}
    done
  done

  # G4: the combined build's tests, as CI runs them.
  step "tests.combined.plain" workspace combined plain plain \
    --workspace --exclude ax-web --exclude ax-desktop-client \
    --no-default-features --features ax-cli/replication -- ${ROOT_ONLY_SKIPS[@]+"${ROOT_ONLY_SKIPS[@]}"}
  step "tests.combined.intelligence" ax-mcp+ax-cli combined intelligence intelligence \
    -p ax-mcp -p ax-cli --no-default-features \
    --features "ax-cli/replication ax-cli/intelligence" -- ${ROOT_ONLY_SKIPS[@]+"${ROOT_ONLY_SKIPS[@]}"}

  # G4: the brain_scale budget at 100k rows (release, ignored by default).
  step "tests.ax-memory.brain_scale_100k" ax-memory brain_scale plain plain \
    --release -p ax-memory --test brain_scale -- \
    --ignored --exact cue_and_archive_search_stay_inside_budget_at_100k_rows

  # tests.json from the recorded runs, with the commit (S09), the dirty
  # flag (F10) and the root-only skips (F07).
  skipped_json=""
  if [ "$run_as_root" = true ]; then
    sep=""
    for t in "${ROOT_ONLY_TESTS[@]}"; do
      skipped_json="$skipped_json$sep\"$t (root only)\""
      sep=","
    done
  fi
  {
    printf '{"schema_version":1,"commit":"%s","dirty":%s,"run_as_root":%s,"skipped_tests":[%s],"results":[' \
      "$head_commit" "$dirty" "$run_as_root" "$skipped_json"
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
      (cd "$root" && AX_MEMORY_BENCH_COMMIT="$head_commit" AX_MEMORY_BENCH_DIRTY="$dirty" \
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
  # C01a-F09: the binary records the commit it was built from, only when
  # the tree is clean (a dirty build is not that commit).
  build_commit=""
  if [ "$dirty" = false ]; then
    build_commit="$head_commit"
  fi
  (cd "$root" && AX_BENCH_BUILD_COMMIT="$build_commit" cargo build --locked --release -p ax-bench) \
    >"$logs/ax-bench-build.log" 2>&1 || {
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
  --commit "$commit"
  --frozen "$root/benchmarks/intelligence/FROZEN.json"
)
if [ -n "$cases_file" ]; then
  gate_args+=(--cases "$cases_file")
fi

set +e
if [ -n "$heldout" ]; then
  (cd "$root" && AX_BENCH_HELDOUT="$heldout" "$bench" "${gate_args[@]}")
else
  (cd "$root" && "$bench" "${gate_args[@]}")
fi
code=$?
set -e
exit "$code"
