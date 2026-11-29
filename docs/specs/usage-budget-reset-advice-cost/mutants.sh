#!/usr/bin/env bash
# Hand-written mutants for the Usage page change. Each mutant is one plausible
# bug; the named test must fail on it. The runner proves it ran every mutant:
# the source text must be found exactly as often as stated, the test command
# must report failing tests (a build error does not count as a kill), and the
# file must be byte-identical to its original afterwards.
#
#   bash docs/specs/usage-budget-reset-advice-cost/mutants.sh            # all mutants
#   bash docs/specs/usage-budget-reset-advice-cost/mutants.sh --control  # negative control: must exit 1
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

U=crates/ax-usage/src
P=crates/ax-pi/src
M=crates/ax-mcp/src
W=crates/ax-admin/web-ui
killed=0; survived=0; total=0

apply() { # file old new count
  python3 - "$1" "$2" "$3" "$4" <<'PY'
import sys
path, old, new, count = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
text = open(path, encoding="utf-8").read()
found = text.count(old)
if found != count:
    sys.exit(f"mutant not applied: expected {count} occurrence(s) of {old!r} in {path}, found {found}")
open(path, "w", encoding="utf-8").write(text.replace(old, new))
PY
}

mutant() { # name file old new count kind test-command...
  local name="$1" file="$2" old="$3" new="$4" count="$5" kind="$6"; shift 6
  total=$((total + 1))
  cp "$file" "$WORK/original"
  apply "$file" "$old" "$new" "$count"
  if cmp -s "$file" "$WORK/original"; then
    cp "$WORK/original" "$file"; echo "ERROR $name: the mutation changed nothing"; exit 1
  fi
  local status=0
  "$@" >"$WORK/out" 2>&1 || status=$?
  cp "$WORK/original" "$file"
  cmp -s "$file" "$WORK/original" || { echo "ERROR $name: $file was not restored"; exit 1; }
  local failed_tests=1
  if [ "$kind" = rust ]; then grep -q "^test result: FAILED" "$WORK/out" || failed_tests=0
  else grep -Eq "^ℹ fail [1-9]" "$WORK/out" || failed_tests=0; fi
  if [ "$status" -ne 0 ] && [ "$failed_tests" -eq 1 ]; then
    killed=$((killed + 1)); echo "KILLED   $name"
  elif [ "$status" -ne 0 ]; then
    echo "ERROR $name: the command failed without failing tests (build error?)"; tail -20 "$WORK/out"; exit 1
  else
    survived=$((survived + 1)); echo "SURVIVED $name"
  fi
}

usage() { cargo test -p ax-usage --lib -- "$@"; }
pi() { cargo test -p ax-pi -- "$@"; }
mcp() { cargo test -p ax-mcp --lib -- "$@"; }
web() { (cd "$W" && node --experimental-strip-types --test src/usageModel.test.ts); }

if [ "${1:-}" = "--control" ]; then
  # A change that alters no behaviour must be reported as survived, and the run must fail.
  mutant "control: a comment changes nothing" "$U/budget.rs" \
    "    reset_at_ms.filter(|ms| *ms >= month_from_ms)" \
    "    reset_at_ms.filter(|ms| *ms >= month_from_ms) // control" 1 rust usage reset_tests
else
  mutant "M01 a reset at the first millisecond of the month is dropped" "$U/budget.rs" \
    "reset_at_ms.filter(|ms| *ms >= month_from_ms)" "reset_at_ms.filter(|ms| *ms > month_from_ms)" 1 rust usage reset_tests
  mutant "M02 an event at the reset moment is not counted" "$U/cost_report.rs" \
    ".filter(|row| row.created_at >= reset)" ".filter(|row| row.created_at > reset)" 1 rust usage reset_tests
  mutant "M03 a session that starts at the reset moment is not counted" "$U/savings.rs" \
    "entry.started_at.is_some_and(|at| at >= from_ms)" "entry.started_at.is_some_and(|at| at > from_ms)" 1 rust usage reset_tests
  mutant "M04 the reset day is not a counted working day" "$U/budget.rs" \
    "count_from.is_none_or(|from| *d >= from)" "count_from.is_none_or(|from| *d > from)" 1 rust usage reset_tests
  mutant "M05 undo leaves resetAt in the file" "$U/budget.rs" \
    'budget.remove("resetAt");' '' 1 rust usage reset_tests
  mutant "M06 undo creates a budget section" "$U/budget.rs" \
    'if let Some(budget) = obj.get_mut("budget").and_then(Value::as_object_mut) {
                    budget.remove("resetAt");
                }' 'obj.entry("budget").or_insert_with(|| Value::Object(Default::default()));' 1 rust usage reset_tests
  mutant "M07 the spend before the reset is not reported" "$U/cost_report.rs" \
    "snapshot.spend_before_reset_usd = (all.current_spend_usd - snapshot.current_spend_usd).max(0.0);" "" 1 rust usage reset_tests
  mutant "M08 a negative resetAt is accepted" "$U/budget.rs" \
    "Some(v) if v.fract() == 0.0 && (0.0..=MAX_EXACT).contains(&v) => Some(v as i64)," "Some(v) if v.fract() == 0.0 => Some(v as i64)," 1 rust usage reset_tests
  mutant "M09 a token class nobody reported reads as zero" "$U/cost_report.rs" \
    "let known = |n: i64, known: bool| known.then_some(n);" "let known = |n: i64, _known: bool| Some(n);" 1 rust usage usage_tests
  mutant "M10 a euro display ignores the rate" "$U/cost_report.rs" \
    "Some(per_usd) => (currency_label(settings), per_usd)," "Some(_) => (currency_label(settings), 1.0)," 1 rust usage usage_tests
  mutant "M11 two failed calls already give advice" "$U/advice.rs" \
    "if tool.failed >= MIN_FAILED_CALLS {" "if tool.failed + 1 >= MIN_FAILED_CALLS {" 1 rust usage advice
  mutant "M12 an answer at the threshold counts as large" "$U/advice.rs" \
    "response_tokens_est > ?1" "response_tokens_est >= ?1" 3 rust usage advice
  mutant "M13 a failed call counts as a large answer" "$U/advice.rs" \
    "WHEN ok != 0 AND response_tokens_est > ?1 THEN 1 ELSE 0" "WHEN response_tokens_est > ?1 THEN 1 ELSE 0" 1 rust usage advice
  mutant "M14 the call log of every project is counted" "$U/advice.rs" \
    "WHERE project = ?2 AND created_at >= ?3" "WHERE ?2 = ?2 AND created_at >= ?3" 1 rust usage advice
  mutant "M15 advice is not ordered by what can be avoided" "$U/advice.rs" \
    "        b.avoidable_tokens
            .cmp(&a.avoidable_tokens)
            .then_with(|| b.calls.cmp(&a.calls))" "        b.calls.cmp(&a.calls)" 1 rust usage advice
  mutant "M16 advice stays under the alternative, not the called tool" "$P/report.rs" \
    "let label = call.map_or(alternative, |tool| &tool.tool_name);" "let label = alternative;" 1 rust pi advice_tests
  mutant "M17 every stored item is called read-guard advice" "$P/report.rs" \
    "call.is_some_and(|tool| tool.input_hash == READ_GUARD_HASH)" "call.is_some()" 1 rust pi advice_tests
  mutant "M18 an item without a size is called measured" "$P/report.rs" \
    "group.measured = group.tokens > 0;" "group.measured = true;" 1 rust pi advice_tests
  mutant "M19 a call-log error drops the stored advice" "$P/report.rs" \
    "        Err(err) => Some(err),
    };
    let json" "        Err(err) => return Err(err),
    };
    let json" 1 rust pi advice_tests
  mutant "M20 the read size is rounded down" "$P/integration.rs" \
    "meta.len().div_ceil(4)" "(meta.len() / 4)" 1 rust pi a_guarded_read
  mutant "M21 a guarded read records no size" "$P/integration.rs" \
    "    let output_token_estimate = guarded_read_tokens(tool_name, &arguments).await;" \
    "    let output_token_estimate: Option<u32> = None;" 1 rust pi a_guarded_read
  mutant "M22 reset is not a write action" "$M/tools.rs" \
    'pub const BUDGET_WRITE_ACTIONS: &[&str] = &["set", "reset"];' 'pub const BUDGET_WRITE_ACTIONS: &[&str] = &["set"];' 1 rust mcp budget
  mutant "M23 undo stores a new reset instead of removing it" "$M/tools.rs" \
    "let reset_at = (!undo).then(ax_usage::budget_reset_now_ms);" "let reset_at = Some(ax_usage::budget_reset_now_ms());" 1 rust mcp budget
  mutant "M24 a failed usage read hides the reason" "$M/tools.rs" \
    'out.insert("usageError".into(), Value::String(err));' 'let _ = err;' 1 rust mcp usage
  mutant "M25 the ring shows the multiple one percent too late" "$W/src/usageModel.ts" \
    "if (percent < 200) return" "if (percent <= 200) return" 1 node web
  mutant "M26 the multiple is rounded up" "$W/src/usageModel.ts" \
    "percent >= 1000 ? Math.floor(percent / 100)" "percent >= 1000 ? Math.round(percent / 100)" 1 node web
  mutant "M27 exactly on budget reads as over budget" "$W/src/usageModel.ts" \
    "remainingUsd !== null && remainingUsd < 0 ? -remainingUsd : null" "remainingUsd !== null && remainingUsd <= 0 ? -remainingUsd : null" 1 node web
  mutant "M28 the ring turns red only above the budget" "$W/src/usageModel.ts" \
    "percent >= 100 ? 'danger'" "percent > 100 ? 'danger'" 1 node web
  mutant "M29 imported sessions alone do not count as use" "$W/src/usageModel.ts" \
    "(u.events > 0 || u.sessionsMerged > 0 || u.cost > 0)" "(u.events > 0 || u.cost > 0)" 1 node web
  mutant "M30 advice in the page is ordered by calls only" "$W/src/usageModel.ts" \
    ".sort((a, b) => b.avoidableTokens - a.avoidableTokens || b.calls - a.calls || a.label.localeCompare(b.label));" \
    ".sort((a, b) => b.calls - a.calls || a.label.localeCompare(b.label));" 1 node web
  mutant "M31 the undo call is a plain reset" "$W/src/usageModel.ts" \
    "return undo ? { action: 'reset', undo: true } : { action: 'reset' };" "return { action: 'reset' };" 1 node web
  mutant "M34 the advice window reaches back forever" "$U/advice.rs" \
    "let from_ms = now_ms - ADVICE_WINDOW_DAYS * 86_400_000;" "let from_ms = 0 * now_ms;" 1 rust usage advice
  mutant "M35 the month usage follows the budget reset" "$U/cost_report.rs" \
    "    let (report, _, settings) = collect_report(&query, project).await?;
    let range = resolve_period(UsagePeriod::MonthToDate, None, None)?;" \
    "    let (mut report, snapshot, settings) = collect_report(&query, project).await?;
    if snapshot.reset_at_ms.is_some() { report.events = 0; }
    let range = resolve_period(UsagePeriod::MonthToDate, None, None)?;" 1 rust usage database_tests
  mutant "M36 a reset alone switches the budget on" "$U/budget.rs" \
    'budget.insert("resetAt".into(), serde_json::json!(ms));' \
    'budget.insert("resetAt".into(), serde_json::json!(ms)); budget.insert("enabled".into(), Value::Bool(true));' 1 rust usage reset_tests
  mutant "M37 read_advice drops the call log" "$P/integration.rs" \
    "let call_log = ax_usage::call_log_advice(project, now).await;" "let call_log = { let _ = (project, now); Ok(Vec::new()) };" 1 rust pi read_advice
  mutant "M33 tenths of the multiple are rounded to the nearest" "$W/src/usageModel.ts" \
    "Math.floor(percent / 10) / 10" "Math.round(percent / 10) / 10" 1 node web
  mutant "M32 a session with only output tokens has no use" "$W/src/usageModel.ts" \
    "(e.turns > 0 || e.inputTokens + e.outputTokens > 0)" "(e.turns > 0 || e.inputTokens > 0)" 1 node web
fi

echo "mutants: $total run, $killed killed, $survived survived"
[ "$survived" -eq 0 ] && [ "$total" -gt 0 ]
