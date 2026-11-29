#!/usr/bin/env bash
# Changed-line coverage for the Rust logic of the Usage page change (ax-usage, ax-pi).
# Counts the lines this change added outside test code, and fails when fewer
# than 90% of the ones the compiler instrumented were executed by the tests.
#   bash docs/specs/usage-budget-reset-advice-cost/coverage.sh [BASE_COMMIT]
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
BASE="${1:-784e7f14}"
OUT="$(mktemp -d)"
trap 'rm -rf "$OUT"' EXIT
cargo llvm-cov -p ax-usage -p ax-pi --lcov --output-path "$OUT/lcov.info" -- --test-threads=4 >"$OUT/run.log" 2>&1 \
  || { tail -30 "$OUT/run.log"; echo "the coverage run failed"; exit 1; }
[ -s "$OUT/lcov.info" ] || { echo "no coverage data was written"; exit 1; }
python3 - "$BASE" "$OUT/lcov.info" <<'PY'
import subprocess, sys, re, os
base, lcov = sys.argv[1], sys.argv[2]
files = ["crates/ax-usage/src/advice.rs", "crates/ax-usage/src/budget.rs", "crates/ax-usage/src/cost_report.rs",
         "crates/ax-usage/src/savings.rs", "crates/ax-pi/src/report.rs", "crates/ax-pi/src/integration.rs"]
root = os.getcwd()
hits = {}
current = None
for line in open(lcov, encoding="utf-8"):
    line = line.strip()
    if line.startswith("SF:"):
        current = os.path.relpath(line[3:], root)
    elif line.startswith("DA:") and current:
        n, count = line[3:].split(",")[:2]
        hits.setdefault(current, {})[int(n)] = max(int(count), hits.get(current, {}).get(int(n), 0))
total = covered = 0
missed = []
for path in files:
    if path not in hits:
        sys.exit(f"no coverage data for {path}")
    text = open(path, encoding="utf-8").read().split("\n")
    # Test modules start at a `#[cfg(test)]` line; everything from the first one that opens a module is test code.
    test_from = next((i + 1 for i, l in enumerate(text) if l.strip() == "#[cfg(test)]" and i + 1 < len(text) and text[i + 1].startswith("mod ")), len(text) + 1)
    diff = subprocess.run(["git", "diff", "-U0", base, "--", path], capture_output=True, text=True, check=True).stdout
    added = set()
    for m in re.finditer(r"^@@ -\S+ \+(\d+)(?:,(\d+))? @@", diff, re.M):
        start, count = int(m.group(1)), int(m.group(2) or 1)
        added.update(range(start, start + count))
    for n in sorted(added):
        if n >= test_from or n not in hits[path]:
            continue  # test code, or a line with no instrumented code (comments, braces, signatures)
        total += 1
        if hits[path][n] > 0:
            covered += 1
        else:
            missed.append(f"{path}:{n}: {text[n - 1].strip()}")
if total == 0:
    sys.exit("no changed lines were found; the base commit or the file list is wrong")
percent = covered * 100.0 / total
print(f"changed-line coverage: {covered}/{total} lines = {percent:.1f}%")
for m in missed:
    print("  not executed:", m)
sys.exit(0 if percent >= 90.0 else 1)
PY
