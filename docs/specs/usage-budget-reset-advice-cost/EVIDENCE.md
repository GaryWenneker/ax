# EVIDENCE: Usage page — budget reset, working savings advice, working tokens and cost

Spec: [SPEC.md](SPEC.md), approved by the owner in chat on 2026-11-29 ("Yes, approved"), with six revisions recorded at its end (R1–R6). Tier 2.

- Branch: `usage-budget-reset-advice`, worktree `/Users/gary/io/ax-wt/usage-budget-reset` (R1).
- Source state of the gauntlet run below: `d8c3f26b1ebf76940a3961fb2961698a0776e482`.
- Toolchain: `rustc 1.100.0 (0ef1bc386 2026-11-09)`, `cargo 1.100.0 (3acc79c0c 2026-11-05)`, node `v26.13.1`, `cargo-llvm-cov 0.9.1`.
- Rerun everything: `bash docs/specs/usage-budget-reset-advice-cost/gauntlet.sh`

## What was wrong, and what it is now

| | Before | Now |
|---|---|---|
| Budget | 1204% with no way to start again; the ring looked the same at 101% and 1204% | **Reset** and **Undo reset** on the card, `ax_budget action=reset`, `ax budget reset`. From twice the budget the ring shows the multiple ("12x the budget") and "Over by" replaces a negative "Left" |
| Savings advice | `ax_node → ax_node, 2443 calls, 0 tokens, 0%` | Listed under the tool that was called (`read → ax_node`), with a sentence, the avoidable tokens, or "size not measured"; plus advice from the call log |
| Tokens and cost | "No model use recorded yet" | This month's model calls, tokens, cost and cost per model, from the same data as `ax costs` |

## Spec to test

Rust tests are named `crate::module::test`; web tests are in `crates/ax-admin/web-ui/src/usageModel.test.ts`.

| Spec | Verified by |
|---|---|
| A1 reset writes `budget.resetAt`, keeps other keys | `ax_usage budget::reset_tests::saving_a_reset_writes_only_reset_at`, `…a_reset_into_a_file_without_a_budget_section_adds_only_reset_at`, `ax_mcp tools::tests::budget_reset_stores_the_moment_and_undo_removes_it` |
| A2 undo removes it, succeeds with nothing to undo | `…undoing_a_reset_removes_reset_at_and_keeps_the_rest`, `…undoing_without_a_reset_succeeds_and_adds_no_budget_section`, the same `ax_mcp` test |
| A3 spend before the reset is not compared | `ax_usage cost_report::reset_tests::spend_before_the_reset_is_not_compared_with_the_budget`, `…an_event_at_the_reset_moment_counts`, `…the_decision_and_the_banner_follow_the_counted_spend`, `budget::reset_tests::the_month_json_reports_the_reset_and_the_spend_before_it` |
| A4 imported sessions | `…an_imported_session_counts_only_when_it_started_at_or_after_the_reset`, `…a_session_with_priced_events_after_the_reset_is_counted_once_by_its_events`, `…since_keeps_later_sessions_and_rebuilds_the_totals`, `…since_leaves_out_a_session_without_a_start_time` |
| A5 a reset from an earlier month is ignored | `budget::reset_tests::a_reset_from_an_earlier_month_has_no_effect`, `cost_report::reset_tests::a_reset_from_before_this_month_is_ignored` |
| A6 a bad `resetAt` is ignored and named | `budget::reset_tests::a_reset_at_that_is_not_a_whole_non_negative_number_is_ignored_and_named`, `…a_null_reset_at_is_no_reset_and_no_complaint` |
| A7 projection from the reset day | `budget::reset_tests::the_projection_after_a_reset_uses_the_working_days_since_the_reset`, `…the_trailing_average_does_not_reach_back_before_the_reset`, `…a_reset_on_a_day_with_no_working_day_since_projects_the_counted_spend`, `…without_a_reset_the_projection_is_what_project_budget_gives`, `cost_report::reset_tests::the_projection_counts_working_days_from_the_reset_day` |
| A8 admin only, counts as a change | `ax_mcp remote::server::client_scope_tests::a_budget_reset_and_its_undo_are_changes_only_an_admin_may_make` |
| A9 unknown action names the valid ones | `ax_mcp tools::tests::budget_reset_rejects_a_bad_undo_and_an_unknown_action_names_the_valid_ones` |
| A10 CLI | real run below (`ax budget reset`, `--project`, `--undo`); message: `budget::reset_tests::the_reset_message_gives_the_local_time_and_the_undo_message_says_what_counts` |
| B1, B2 Reset / Undo reset on the card | real run in the browser below; call arguments: web test "the reset call and its undo"; fields: "the budget reads the reset moment and the spend before it" |
| B3 the ring | web tests "the meter warms up to the budget and shows the multiple far above it", "the multiple keeps whole tenths exact" |
| B4 "Over by" | web test "over budget is the amount past the budget, or null"; seen in the browser |
| B5 card description | seen in the browser |
| C1 `usage` block | `ax_usage cost_report::usage_tests::usage_reports_calls_tokens_and_cost_per_model`, `…a_token_class_no_event_carried_is_null`, `…cost_is_shown_in_euro_only_with_a_rate`, `…imported_sessions_are_counted_in_the_usage`, `cost_report::database_tests::month_usage_counts_the_recorded_events_and_a_reset_does_not_change_it` |
| C2 `report` unchanged | `ax_mcp tools::tests::month_usage_is_added_next_to_an_untouched_session_report` |
| C3 unreadable usage database | `ax_mcp tools::tests::a_usage_read_that_fails_keeps_the_session_report_and_names_the_reason` |
| C4 a reset does not change `usage` | `cost_report::database_tests::month_usage_counts_the_recorded_events_and_a_reset_does_not_change_it` |
| C5, C6 the card | web tests "month usage reads counts, cost and the per-model split", "month usage with nothing recorded is empty", "a session has use when it has turns or tokens"; seen in the browser |
| C7 text line | `cost_report::usage_tests::the_text_line_gives_cost_and_calls`, the C2 test |
| D1 listed under the called tool | `ax_pi report::advice_tests::advice_is_listed_under_the_tool_that_was_called` |
| D2 a guarded read records a size | `ax_pi` `tests/read_guard_ids.rs`: `a_guarded_read_records_the_size_of_the_file_it_would_have_read`, `a_guarded_read_rounds_the_size_up_and_never_estimates_the_alternative_above_it`, `a_guarded_read_of_a_missing_file_and_a_search_stay_unmeasured`, `a_guarded_read_of_a_folder_stays_unmeasured`; real run through the `ax read-guard` hook |
| D3 "size not measured" | `report::advice_tests::the_text_says_not_measured_where_no_size_was_recorded` |
| D4 large answers | `ax_usage advice::tests::a_tool_with_large_answers_gets_one_item_with_the_tokens_above_the_threshold`, `…stats_count_one_project_from_the_start_of_the_window`, `…call_log_advice_reads_the_last_thirty_days_of_the_usage_database` |
| D5 failed calls | `advice::tests::three_failed_calls_get_an_item_and_two_do_not`, `…failed_calls_without_tokens_report_no_reduction`, `…a_tool_can_get_both_items_and_a_quiet_tool_gets_none` |
| D6 item fields and order | `advice::tests::advice_is_ordered_by_avoidable_tokens_then_calls_then_names`, `report::advice_tests::each_item_names_its_source_rule_and_what_to_do`, `…merged_advice_is_ordered_and_totalled_again`, `…the_advice_report_joins_stored_and_call_log_advice` |
| D7 unreadable call log | `report::advice_tests::a_call_log_that_cannot_be_read_keeps_the_stored_advice_and_names_the_error`, `ax_mcp tools::tests::the_advice_result_names_a_call_log_error_and_is_not_degraded_by_it` |
| D8 the card | web test "advice carries its rule and sentence, and what can be avoided leads"; seen in the browser |
| D9 `ax agent optimize` | real run below; `tests/read_guard_ids.rs::read_advice_joins_the_stored_advice_with_the_call_log` |
| N1 existing `ax_budget` fields | existing `ax_mcp tools::tests::budget_set_writes_the_project_file_and_rejects_bad_input` (not edited) and the month JSON test |
| N2 nothing deleted | reset writes one key in a config file (A1 tests); no SQL in this change writes to a usage table |
| N3 admin only | A8 test and the existing `budget_checks_are_admin_reads_and_set_is_a_change` (not edited) |
| N4 `ax costs` totals | `cost_report::reset_tests::the_cost_summary_says_since_when_the_budget_counts`; real run: "Spent" is the same before and after the reset |
| N5 older admin UI | existing fields kept (C2 test; D6 test asserts the old item fields); existing web test "advice is ordered by calls" passes unedited |
| N6 wording | the `note` of `ax_budget` and the banner texts are unchanged |
| N7 existing tests | one existing test helper gained a field (`session_entry` in `cost_report.rs`: `started_at: None`), with no assertion changed. No other existing test was edited. New UI colours use `--warn`, `--danger`, `--ok` |
| N8 dependencies | `git diff 784e7f14 -- '*Cargo.toml' '*package.json' '*lock*'` is empty |

## Gauntlet

One run of `gauntlet.sh` at the source state above.

| Layer | Command | Result |
|---|---|---|
| Format | `cargo fmt … -- --check`, the changed Rust files | 14 of 14 changed files formatted; 3 untouched files have older drift (baseline) |
| Lint | `cargo clippy -p ax-usage -p ax-pi -p ax-mcp -p ax-cli --all-targets -- -D warnings` | 0 errors, 0 warnings |
| Rust tests | `cargo test -p ax-usage -p ax-pi -p ax-mcp -p ax-cli -- --test-threads=4` | 1482 passed, 0 failed, 2 ignored, in 41 test binaries |
| Rust tests, second run of the new groups | `cargo test -p ax-usage -p ax-pi --lib -- reset_tests usage_tests advice` | 52 passed, 0 failed |
| Web tests | `npm test` in `crates/ax-admin/web-ui` | 264 passed, 0 failed |
| Types | `npm run typecheck` (`tsc` and the tools config) | exit 0 |
| Production build | `npm run build` | exit 0, ✓ built in 1.08s |
| Mutants, negative control | `mutants.sh --control` | 1 run, 0 killed, 1 survived, exit 1 (required) |
| Mutants | `mutants.sh` | 37 run, 37 killed, 0 survived |
| Changed-line coverage | `coverage.sh` (`cargo llvm-cov -p ax-usage -p ax-pi`, fails under 90%) | 445/458 lines = 97.2% |
| Real execution | `real-run.sh` | see "Real run" |

Changed lines the tests did not execute (13):

```text
crates/ax-usage/src/advice.rs:93: 0.0
crates/ax-usage/src/advice.rs:147: .map_err(|e| e.to_string())?;
crates/ax-usage/src/budget.rs:542: return Err(format!(
crates/ax-usage/src/budget.rs:543: "unknown mode {raw:?}: use cheap, balanced or quality"
crates/ax-usage/src/budget.rs:544: ));
crates/ax-usage/src/budget.rs:559: pub fn save_global_budget_reset(reset_at_ms: Option<i64>) -> Result<std::path::PathBuf, String> {
crates/ax-usage/src/budget.rs:560: let path = global_config_path().ok_or_else(|| "home directory is not available".to_string())?;
crates/ax-usage/src/budget.rs:561: save_budget_reset_to(&path, reset_at_ms)
crates/ax-usage/src/budget.rs:562: }
crates/ax-usage/src/cost_report.rs:781: summary.session_cost
crates/ax-usage/src/savings.rs:895: }
crates/ax-usage/src/savings.rs:900: }
crates/ax-pi/src/report.rs:362: }
```

These are: the global-config variant of the reset save (`save_global_budget_reset`, run in the real run with `ax budget reset`), two defensive branches (`0.0` for a large answer without tokens, the SQL error mapping), one arm that reuses an already loaded session summary, three closing braces the tool counts as lines, and three lines of older code the formatter rewrapped.

### Things that went wrong on the way

- **Unrelated tests that fail on this machine.** Before the passing run, three full runs stopped in tests this change does not touch, and one run was itself terminated from outside: `ax_mcp` `tests/neural_preflight.rs::absent_and_disabled_preflights_match` (twice), `ax_mcp daemon_lock::tests::stop_asks_politely_first_and_then_force_kills` (once), and once the test process was terminated from outside (SIGTERM). The first compares two preflights that each print the live budget percentage of `~/.ax/usage.db`; the log shows `6373%` against `6372%`, because other agents were spending while it ran. The second is a wall-clock test and passed 2 of 2 alone. The gauntlet now gives its Rust tests an empty usage database of their own and four test threads. No test was changed for this. Both tests are worth making hermetic; that is outside this spec.
- **Format gate.** `cargo fmt --check` fails on three files this change does not touch (`ax-mcp/src/server.rs`, `ax-usage/src/context_cache.rs`, `ax-usage/src/working_context.rs`). The gate checks the 14 changed Rust files and lists the others as baseline. Negative control: a misformatted line added to `advice.rs` made the gate print `not formatted: crates/ax-usage/src/advice.rs` and stop.
- **Coverage first measured 87.3%** (400 of 458 changed lines), under the 90% bar. The misses were the wrappers that open the usage database and four branches. Tests were added for them (`database_tests`, `call_log_advice_reads…`, three reset tests, two read-guard tests), with four mutants (M34–M37) to prove the new tests can fail.
- **Found in the real run and fixed with a failing test first:** after a reset "Spent" read `US$ -0,00` (an empty float sum is negative zero); the cost summary showed the whole month's "Spent" next to a reset "Remaining" with no explanation (it now prints "Budget counts since" and "Not counted").

## Mutants

`mutants.sh`, hand-written, each one a plausible bug. The runner requires the source text to be found exactly as often as stated, requires failing tests (a build error is not a kill), and checks the file is restored byte for byte.

```text
KILLED   M01 a reset at the first millisecond of the month is dropped
KILLED   M02 an event at the reset moment is not counted
KILLED   M03 a session that starts at the reset moment is not counted
KILLED   M04 the reset day is not a counted working day
KILLED   M05 undo leaves resetAt in the file
KILLED   M06 undo creates a budget section
KILLED   M07 the spend before the reset is not reported
KILLED   M08 a negative resetAt is accepted
KILLED   M09 a token class nobody reported reads as zero
KILLED   M10 a euro display ignores the rate
KILLED   M11 two failed calls already give advice
KILLED   M12 an answer at the threshold counts as large
KILLED   M13 a failed call counts as a large answer
KILLED   M14 the call log of every project is counted
KILLED   M15 advice is not ordered by what can be avoided
KILLED   M16 advice stays under the alternative, not the called tool
KILLED   M17 every stored item is called read-guard advice
KILLED   M18 an item without a size is called measured
KILLED   M19 a call-log error drops the stored advice
KILLED   M20 the read size is rounded down
KILLED   M21 a guarded read records no size
KILLED   M22 reset is not a write action
KILLED   M23 undo stores a new reset instead of removing it
KILLED   M24 a failed usage read hides the reason
KILLED   M25 the ring shows the multiple one percent too late
KILLED   M26 the multiple is rounded up
KILLED   M27 exactly on budget reads as over budget
KILLED   M28 the ring turns red only above the budget
KILLED   M29 imported sessions alone do not count as use
KILLED   M30 advice in the page is ordered by calls only
KILLED   M31 the undo call is a plain reset
KILLED   M34 the advice window reaches back forever
KILLED   M35 the month usage follows the budget reset
KILLED   M36 a reset alone switches the budget on
KILLED   M37 read_advice drops the call log
KILLED   M33 tenths of the multiple are rounded to the nearest
KILLED   M32 a session with only output tokens has no use
mutants: 37 run, 37 killed, 0 survived
```

Negative control (`mutants.sh --control`, a comment that changes nothing): reported `SURVIVED`, exit 1, as required.

## Real run

`real-run.sh` builds a sandbox: its own home folder and usage database, a project with a €180 budget, $2,340.56 of priced model use this month (1204%), a call log, and two hits through the real `ax read-guard --ide claude` hook.

CLI (`bash docs/specs/usage-budget-reset-advice-cost/real-run.sh target-dev/debug/ax`):

```text
--- before the reset ---
Budget                 €180.00
Spent                  €2167.19
Remaining              €-1987.19
Projected              €2221.36
Budget usage           1204%
--- ax budget reset ---
Budget counting restarted at 2026-11-29 13:29 in …/ax.json. Spend before that is not counted against this month's budget. No usage was deleted.
--- after the reset ---
Budget                 €180.00
Spent                  €2167.19
Remaining              €180.00
Projected              €0.00
Budget usage           0%
Budget counts since    2026-11-29 13:29
Not counted            €2167.19
--- after the undo ---
Remaining              €-1987.19
Budget usage           1204%
```

`ax agent optimize` in the same sandbox:

```text
1. ax_explore   use: a narrower call   2 calls   7,500 tokens   avoidable: 3,500 tokens (47%)
2. read         use: ax_node           1 call    2,000 tokens   avoidable: 1,360 tokens (68%)
3. ax_node      use: valid arguments   3 calls   120 tokens     avoidable: 120 tokens (100%)
4. rg           use: ax_explore        1 call    size not measured
```

Browser (`real-run.sh … --serve`, ax-admin on port 7098, admin key made for the run), Usage page:

- Tile and ring read **12x the budget**, hint "1204% of €180.00 this month"; "Over by US$ 2.146,16"; badge `deny`.
- **Reset** asks first ("Counting against the budget of €180.00 restarts from now. The US$ 2.340,56 spent so far this month stops counting…"). After confirming: `0% used`, `allow`, "Left US$ 194,40", "Counting since 12:33. US$ 2.340,56 spent before that this month is not counted."
- **Undo reset** asks first; after confirming the card is back at 12x.
- Tokens and cost: 3 model calls, 300.6M tokens, € 2.167,19, split input 240.6M / output 60M, `demo-large` € 1.851,85, `demo-small` € 315,33, `unpriced-model` 1 unpriced.
- Savings advice: five items, most avoidable first, the last one "size not measured".
- No console errors.

Not shown on the owner's own ax-admin (port 58784): that needs its two running processes replaced by the new build, and stopping them was not permitted to the agent. The commands are in the hand-over.

## Review rounds

Skills loaded with `ax_skill`: `old-coder`, `review-loop`, `rust-review`, `typescript-review`, `javascript-review`, `react-review`, all usable.

| Round | Skills (status) | Findings | Fixed |
|---|---|---|---|
| 1 | all six usable | 7 (1 major, 6 minor) | R1-1 major: `-0.00` spend after a reset (test first). R1-2: `optimization_of` unused outside tests (clippy). R1-3: tile read "12x times the budget". R1-4: `h4` under an `h2` card title. R1-5: "1 calls". R1-6: the large-answer sentence named parameters some tools do not have (test first). R1-7: cost summary mixed whole-month "Spent" with reset "Remaining" (test first) |
| 2 | same | 3 (minor) | R2-1: the Pi session block had no label when shown alone. R2-2: `usage.tsx` grew past its size; the three new parts moved to `components/usageCards.tsx`. R2-3: two public constants and two fields without doc comments |
| 3 | same | 0 | — |

Round 3 reread the final diff of every changed file against the four stack skills after the fixes and the added tests.

## Layers not run, and limits

- **Property-based tests:** not run. Tier 2; the budget math is covered by example tests and boundary mutants.
- **Suite in random order:** not available on stable Rust; the three new Rust test groups are run a second time instead.
- **Supply chain:** no dependency changed (N8), so no audit was run.
- **Coverage** is measured for `ax-usage` and `ax-pi`, where the logic is. The glue in `ax-mcp` and `ax-cli` is covered by their unit tests and the real run, not by a coverage number.
- **The web page itself** has no component tests in this repo; its logic is in `usageModel.ts` (tested) and the page was exercised in a real browser.
- **Spend is per machine**, not per project (stated in the spec; the card now says so).
- **Advice rows stored before this change** keep 0 tokens and show "size not measured".
- **The 1204% question.** At the start the server reported 1204% of €180 while `ax costs` computed more. During this work the same server reported 2062%, in line with `ax costs` (the CLI reads the €60 budget of `~/.ax/config.json`, the server the project's €180). The earlier gap was not reproduced and its cause is not established.
- **Isolation.** The gauntlet ran in the worktree. It differs from the main checkout in untracked content: `node_modules` in both web-ui folders are links to the main checkout's, and the build regenerates `crates/ax-web/web-ui/dist`, which is not part of this change.
- **Spec approval** was obtained before implementation. Independent verification: not performed (Tier 2).
