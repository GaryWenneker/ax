#!/usr/bin/env bash
# Hand-written mutants for docs/specs/admin-savings-visible. Each one is a
# plausible bug; the suite must fail on every one. Run from the repo root on a
# clean tree:
#
#   docs/specs/admin-savings-visible/mutants.sh
#
# A mutant counts as applied only when its text was found exactly once and the
# file changed. A mutant that could not be applied, or a test command that
# passes on a mutant, fails the script.
set -uo pipefail
cd "$(git rev-parse --show-toplevel)"
if [[ -n "$(git status --porcelain -- crates)" ]]; then
  echo "crates/ has uncommitted changes; commit first, the script restores with git" >&2
  exit 2
fi

killed=0
survived=0

# mutant <file> <old> <new> <test command...>
mutant() {
  local file="$1" old="$2" new="$3"
  shift 3
  if ! OLD="$old" NEW="$new" python3 - "$file" <<'PY'
import os, sys
path = sys.argv[1]
text = open(path, encoding="utf-8").read()
old, new = os.environ["OLD"], os.environ["NEW"]
if text.count(old) != 1:
    sys.exit(f"mutant text found {text.count(old)} times in {path}, expected 1")
open(path, "w", encoding="utf-8").write(text.replace(old, new))
PY
  then
    echo "NOT APPLIED: $file: $old" >&2
    exit 2
  fi
  if git diff --quiet -- "$file"; then
    echo "NOT APPLIED (no change): $file" >&2
    exit 2
  fi
  if "$@" >/dev/null 2>&1; then
    echo "SURVIVED: $file: $old -> $new"
    survived=$((survived + 1))
  else
    echo "killed:   $file: $old -> $new"
    killed=$((killed + 1))
  fi
  git checkout -- "$file"
}

usage_tests=(cargo test -p ax-usage --lib -- transcript_import claude_transcripts_follow)
mcp_tests=(cargo test -p ax-mcp --lib -- event_source import_and_savings a_failed_import_or)
ui_tests=(node --experimental-strip-types --test crates/ax-admin/web-ui/src/usageModel.test.ts)

mutant crates/ax-usage/src/transcript_import.rs \
  'run.finished.elapsed() < IMPORT_MAX_AGE' 'run.finished.elapsed() > IMPORT_MAX_AGE' "${usage_tests[@]}"
mutant crates/ax-usage/src/transcript_import.rs \
  'if (force || !fresh) && !RUNNING' 'if !fresh && !RUNNING' "${usage_tests[@]}"
mutant crates/ax-usage/src/transcript_import.rs \
  "COALESCE(transport, 'mcp') = 'cli'" "COALESCE(transport, 'mcp') = 'mcp'" "${usage_tests[@]}"
mutant crates/ax-usage/src/transcript_import.rs \
  'GROUP BY tool ORDER BY 2 DESC, 1 LIMIT 3' 'GROUP BY tool ORDER BY 2 ASC, 1 LIMIT 3' "${usage_tests[@]}"
mutant crates/ax-usage/src/transcript_import.rs \
  '} else if error.is_some() {' '} else if error.is_none() {' "${usage_tests[@]}"
mutant crates/ax-usage/src/savings.rs \
  'exists: dir.is_some_and(Path::is_dir),' 'exists: true,' "${usage_tests[@]}"
mutant crates/ax-usage/src/savings.rs \
  '.filter(|dir| !dir.as_os_str().is_empty())' '.filter(|dir| dir.as_os_str().is_empty())' "${usage_tests[@]}"
mutant crates/ax-mcp/src/event_source.rs \
  'args.get("import").and_then(Value::as_bool) != Some(true)' 'args.get("import").and_then(Value::as_bool) != Some(false)' "${mcp_tests[@]}"
mutant crates/ax-mcp/src/tools.rs \
  'out.insert("savingsError".into(), Value::String(err));' 'out.insert("savingsErr".into(), Value::String(err));' "${mcp_tests[@]}"
mutant crates/ax-admin/web-ui/src/usageModel.ts \
  'if (!savings || savings.tokensSaved > 0) return null;' 'if (!savings || savings.tokensSaved >= 0) return null;' "${ui_tests[@]}"
mutant crates/ax-admin/web-ui/src/usageModel.ts \
  "if (!source.exists) return 'folder not found';" "if (source.exists) return 'folder not found';" "${ui_tests[@]}"

echo "mutants: $killed killed, $survived survived"
[[ "$survived" -eq 0 ]]
