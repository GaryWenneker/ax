# Phase 12 fix batch (slice 12-I)

Date: 2026-12-07. Base: branch `ccr-1c3a22de-jkmzkj`, HEAD `bf65d478`. Linux x86_64.

How it was done:
- ax MCP was unreachable (connect timeout). Mode: DEGRADED. The CLI preflight of the `target-dev` debug binary ran once.
- Every build used `--target-dir target-fix` and the slim feature set `--no-default-features --features "minimal-grammars mimalloc replication orchestration"`. Nothing was built with the default, `web` or `desktop` features. `target-fix` was removed afterwards.
- Each fix has a test that failed before the fix. RD-1 was red on HEAD. RD-2, RD-4 and RD-5 were made red by putting back HEAD's code for that one defect in a temporary copy, building it, and running the new tests. The fixed sources were then restored.
- The browser story for RD-3 was written but not run: this slice runs no e2e and no `vite build`.
- Nothing was committed.

Line numbers in "Cause" are those of HEAD `bf65d478`.

Path abbreviations:
- orch = `crates/ax-orchestrator/src`
- srv = `crates/ax-mcp/src/remote/orchestration.rs`
- cli = `crates/ax-cli/src/commands/orch.rs`
- ui = `crates/ax-admin/web-ui/src`

| # | Reproduced on HEAD | Fixed | Red-first tests |
|---|---|---|---|
| RD-1 | yes (CLI and MCP; also with the module on) | yes (rule revised after review: read what is stored) | `upgrade_2026_3_0` (ax-mcp), two `rd1_…` (ax-cli `orchestration_fixes`), `schema::rd1_…` (ax-orchestrator) |
| RD-2 | yes | yes | `rd2_a_replica_…`, `rd2_an_unreadable_role_…`, `rd5_…` (Replica part) |
| RD-3 | yes (by reading the code; the story is not run here) | yes | unit `fix batch RD-3` (agentPageModel), story `fix batch RD-3` |
| RD-4 | yes | yes | `rd4_an_ended_run_with_a_reserved_ledger_row_is_settled_from_its_run` |
| RD-5 | yes | yes | `rd5_a_replay_runs_with_accept_unenforced_and_rd2_never_on_a_replica`; `grants::a_replay_never_uses_a_git_grant` extended |
| RD-6 | not a defect: no spec or doc sets the exit code of a run that ended badly | no change | none |

## RD-1. A read while the module is off upgrades the store, and can panic and answer empty

**Cause.** There were two causes.
1. Every service read calls `ensure_schema` (orch/schema.rs:486), and `check` (orch/schema.rs:502) runs the missing schema steps in a `BEGIN IMMEDIATE` transaction. Nothing tells it that the module is off. The gates let a read through once tables exist (cli:1150 `gate`; srv `has_tables`), so a read on a 2026.3.0 store created `orch_schema_version`, added 9 tables and their columns, and moved rows (step 3). Examples are `runs::fetch_runs` (orch/runs.rs:3532), `schedule::list` (orch/schedule.rs:966) and `service::lease_holder` (orch/service.rs:162). Agent reads also reached the global store this way.
2. The panic came from `SELECT *` on tables whose columns a schema step adds: orch/runs.rs:1854, 1915 and 3516, plus `orch_events`, `orch_schedules` and `orch_workflow_runs`. One connection of the pool ran the steps. Another connection still had the old schema cached, so it prepared `*` with the 37 old columns. SQLite then prepared it again with 42 columns when it ran, and sqlx-sqlite read index 37 of its 37-entry list (row.rs:43). The worker panicked, the row stream ended, and `fetch_all` returned an empty `Ok`. So `ax run list` printed nothing and exited 0. This also happens with the module **on**, on the first read after an upgrade (checked with the built binary).

**Rule (documented in the guide and the CLI reference; revised after review, see "Follow-up" below).** With the module off, a read shows what is stored. It never creates or changes a table, never adds a column and never records a schema step, in the project store or in `~/.ax` (AOO-02-04).
- A store at this build's schema step (17) or later is read in place. Its pool is held, so nothing can upgrade it.
- A store that an older ax wrote is read as it is, through a private view (`stored_view`), described under Fix. A column or table a newer build added reads as its default or as empty.
- Only a table that does not exist at all reads as empty, which is a true empty. A read that fails is an error, never an empty answer and never a panic.
- Stopping work (Access `Shutdown`: cancel, pause, kill switch on, disable or archive) changes the store as on HEAD. On an older store it first brings the store to step 17.
- With the module on, the first read upgrades the store, as before.

**Fix.**
- orch/schema.rs `stored_view(pool)`:
  - A current store: the pool itself, held (`hold_schema`).
  - Any other store: a single-connection in-memory SQLite pool.
    - It attaches the store read-only as `stored` (`file:…?mode=ro`; the URI mode also keeps the file from taking the in-memory flag of the connection).
    - It copies the `orch_*` tables, their rows, indexes and triggers.
    - It brings the copy to step 17 with the same steps the module runs.
    - It then sets `PRAGMA query_only`, so a write through the view fails and is never kept in the copy alone.
  - Other tables a read joins (policy agents, specs, memories) resolve to the attached store, because SQLite resolves an unqualified name in `main` first and then in the attached databases.
  - `has_tables` on a view reads `stored.sqlite_master`, so "nothing stored" still means the store holds no orchestration data.
- cli `open(access)` and srv `open(root, module, access)`: while the module is off and the access is not `Shutdown`, the global and project pools are replaced by their `stored_view`. Policy refresh and policy definitions keep the real project pool.
- Named column lists replace every `SELECT *` on `orch_runs`, `orch_events`, `orch_schedules` and `orch_workflow_runs` (`run_columns!`, `event_columns!`, `schedule_columns!`, `workflow_run_columns!` in orch/schema.rs). A unit test (`schema::tests::the_named_column_lists_are_the_tables_of_the_schema`) holds each list to its table in `SCHEMA`.
- `hold_schema` stays. A held pool on a store behind step 17 still fails with `Disabled` and writes nothing, but the interfaces no longer hold such a store.

Reading the old columns in place, path by path, was rejected. It would need a second, compatible version of each of the about 79 read paths and of the data moves of step 3 and later. The view applies the real steps to a copy instead.

**Red** (HEAD, with only a no-op `hold_schema` stub so that the test compiled):

```text
---- an_upgrade_from_2026_3_0_keeps_every_row_and_setting_and_leaves_the_module_off ----
thread 'sqlx-sqlite-worker-10' panicked at .../sqlx-sqlite-0.9.1/src/row.rs:43:51:
index out of bounds: the len is 37 but the index is 37
thread '…' panicked at crates/ax-mcp/tests/upgrade_2026_3_0.rs:342:21:
runs: {"module":{"enabled":false,…,"reason":"agent orchestration is off on this machine"},"nextCursor":null,"runs":[],"text":"0 runs"}
test result: FAILED. 0 passed; 1 failed

---- rd1_a_read_while_off_on_an_old_store_changes_nothing_and_is_never_an_empty_success ----
panicked at crates/ax-cli/tests/orchestration_fixes.rs:214:9:
ax run list: agent orchestration is off on this machine. Only reading and stopping what is stored work while it is off.
thread 'sqlx-sqlite-worker-5' panicked at .../sqlx-sqlite-0.9.1/src/row.rs:43:51:
index out of bounds: the len is 37 but the index is 37
```

The same with the built HEAD binary on the lifecycle fixture, with the module **on** for the first read: `ax run list` printed the panic and nothing else, and exited 0.

**Follow-up (review of this slice).** The first fix refused such a read ("turn the module on"). That regressed AOO-02-04: before the fix, `ax agent list` and the other reads worked on an older store with the module off. The rule above replaces it.

**Red against the refusal rule** (`stored_view` stubbed to the earlier `hold_schema`):

```text
---- rd1_agent_list_while_off_reads_an_old_machine_store ----
panicked at crates/ax-cli/tests/orchestration_fixes.rs:298:5:
assertion `left == right` failed: ax agent list while off on an old machine store: [err] orchestration is off: the orchestration data here was stored by an older ax (no schema step recorded), and this build reads schema step 17. Nothing is created or upgraded while the module is off; turn it on to upgrade the store: `ax settings set orchestration.enabled=true`
  left: 1
 right: 0
---- rd1_a_read_while_off_on_an_old_store_lists_what_is_stored_and_changes_nothing ----
panicked at crates/ax-cli/tests/orchestration_fixes.rs:230:9:
assertion `left == right` failed: ax run list while off: agent orchestration is off on this machine. Only reading and stopping what is stored work while it is off.
  left: 1
 right: 0
---- an_upgrade_from_2026_3_0_keeps_every_row_and_setting_and_leaves_the_module_off ----
panicked at crates/ax-mcp/tests/upgrade_2026_3_0.rs:355:51:
runs while off: orchestration is off: the orchestration data here was stored by an older ax (no schema step recorded), and this build reads schema step 17. …
```

**Green.**
- `upgrade_2026_3_0` (1 passed). Step 1b calls the MCP actions `runs`, `schedules`, `overview`, `workers`, `agents` and `health` with the module off.
  - Every action is `Ok` and none answers `empty`.
  - `runs` lists `r-done`, `r-lost`, `r-next` and `r-wait`, `schedules` lists `nightly`, and `agents` lists the global `g-helper` and `g-writer`.
  - After each one, both stores have the same tables and columns, and neither has `orch_schema_version`.
  - On `stored_view`, `runs::list_runs` returns the 4 runs, `schedule::list` returns 1 schedule and `service::lease_holder` succeeds.
  - A `DELETE` through the view fails.
- `orchestration_fixes::rd1_a_read_while_off_on_an_old_store_lists_what_is_stored_and_changes_nothing`: the built binary runs on the 2026.3.0 fixture with the module off.
  - `ax run list` and `ax run list --json` list exactly the 2 stored runs (`r-done`, `r-lost`). `ax run show r-lost`, `ax schedule list`, `ax worker health` and `ax agent list` exit 0.
  - No table or column is added, no `orch_schema_version` appears, and nothing panics.
  - With the module on, `ax run list --json` lists both runs.
- `orchestration_fixes::rd1_agent_list_while_off_reads_an_old_machine_store` (the earlier pink FB-P3, moved above the bar by the review; red first): a 2026.3.0 `~/.ax/global.db` with the global agent `g-helper`, module off. `ax agent list --json` exits 0 and lists `g-helper`, and the machine store's tables, columns and steps are unchanged.
- `ax-orchestrator tests/schema.rs::rd1_a_stored_view_reads_what_is_stored_and_changes_nothing`:
  - A store with no orchestration table reads as empty (`has_tables` false), and its other tables are read through the view.
  - A 2026.3.0 store lists its run, with the newer columns at their defaults, and a write through the view fails.
  - A current store is read in place.
  - No store is changed.

## RD-2. A Replica executes runs started from the CLI

**Cause.** `exec::start` (orch/exec.rs:1457) stores the run (:1463) and, with `Here`, claims and executes it in this process. It never checks the replication role. `ax agent run` and `ax run replay` without `--no-wait` reach it through `start_here` (cli:2060, 2077). `exec::work_once` (orch/exec.rs:1389) also executes in this process without a check. Only the service loop and `run_once` (orch/service.rs:1136) refused a Replica.

**Fix.** orch/service.rs `require_primary(registry)` is the one check: a Replica is refused, and so is a role that cannot be read (fail closed). `run_once` uses it instead of its own copy. `exec::start` calls it before anything is stored when it executes here (`here` is set), and `exec::work_once` calls it before it claims. A run queued with `--no-wait` is left to the service, which checks the same.

**Red** (HEAD's `exec::start` and `work_once` put back):

```text
---- rd2_a_replica_executes_no_run_started_from_the_cli ----
panicked at crates/ax-cli/tests/orchestration_fixes.rs:257:5:
assertion `left != right` failed: ax agent run on a Replica was accepted: run 68ab7bc4e9944737877f1168d01719f2 is completed
stand-in done
---- rd2_an_unreadable_role_executes_no_run ----
assertion `left != right` failed: accepted with an unreadable role: run 1a4bf7e4d57e40b1b1d5321e3b1f1eb0 is completed
```

**Green.** All three tests use the built binary with a scratch home and a stand-in `claude` that writes a marker:
- `rd2_a_replica_…`: `local_replication_status.role = 'replica'`. The command exits non-zero with "this node is a Replica: the Primary schedules and executes". There is no marker, and no run is stored.
- `rd2_an_unreadable_role_…`: the `role` column is renamed. The command exits non-zero with "the replication role cannot be read (…); nothing runs until it can". There is no marker.
- `rd5_…`, last part: `ax run replay --accept-unenforced` on a Replica exits non-zero with the Replica message, and the marker count does not change.

## RD-3. The agent Definition tab shows "No text." when its read fails

**Cause.** ui/pages/agents.tsx:466 took the body as `''` when the `ax_agents {name}` answer was `isError` or got no answer. Line 512 then showed "No text.". The source view of a key without the admin grant (:513) showed an empty `<pre>` the same way.

**Fix.**
- ui/agentPageModel.ts: `agentBody(data)` and `AGENT_TEXT` (`isEmpty`: a blank text).
- The Definition tab and the no-grant source view read `ax_agents {name}` through `QueryView`. A refusal shows "The text of <agent> could not be read" with the server's words and Try again. A call without an answer shows "<environment> could not be reached for the text of <agent>". Only a blank text shows "No text.".
- The no-grant note now says why only the text is shown: "The fields of the source need the admin grant, which this key does not have; this is its text."

**Red** (`node --test src/agentPageModel.test.ts` before the model change):

```text
# SyntaxError: The requested module './agentPageModel.ts' does not provide an export named 'AGENT_TEXT'
# fail 1
```

The story `fix batch RD-3: a failed read of the agent text shows the error and Try again, never No text.` was added to `e2e/orchestration-views.spec.ts`. It answers `ax_agents {name: "e2e-writer"}` with `isError` ("agent store locked") and then with an aborted request. It expects the error, Try again, and no "No text.". It was not run here (another session holds the browser suite). By the code at HEAD it would find "No text.".

**Green.** `npm test`: 657 tests, 657 passed. `npx tsc --noEmit -p .` and `-p tsconfig.tools.json` (which includes e2e) are clean.

## RD-4. Ended runs keep a `reserved` ledger row

**Cause.**
- The ledger row of an attempt is settled only by `runs::finish` (orch/runs.rs, the `INSERT … ON CONFLICT DO UPDATE` after the run's end).
- A run that an older binary ends gets no ledger write. That binary knows no ledger, and step 16 left the run's row `reserved` because the run was still queued when the store was upgraded. So does a run that this build cancels before it starts (`runs::cancel`, orch/runs.rs:2830).
- Spend (`SPENT_SQL`, orch/runs.rs:1246) then counts the reservation, not the cost the run reported (12-D observation 1: a run that ended with $0.50 reported still counted its $2.00 reservation).
- The row reads as `reserved`, which means "the attempt has not ended" (`LedgerRow.kind`).

**Rule (SPEC-11 U1: "Spend is the sum over the ledger: reported where known, else reserved"; unknown is never $0.00).** A ledger row still `reserved` whose attempt has ended (a later attempt exists, or the run is in an end state) is counted from the run row:
- the cost the run reported for its current attempt (kind `reported`);
- otherwise, unknown at its reservation (kind `unknown`).

This happens when the ledger is read, so nothing is written. That works on a store read while the module is off, and adds no write to every open (N14). A run that never started and ended with no cost still counts its reservation as unknown, as an ended attempt without a reported cost does in this build (see the pink gate below).

**Fix.** orch/runs.rs `settled_reported!` and `settled_kind!` (with `active_states!`) are used by `LEDGER_OF_RUN_SQL` (now joined with its run), `SPENT_SQL` and `agent_costs`. The query plans keep their indexes: `plans` tests pass.

**Red** (HEAD's ledger reads put back):

```text
---- rd4_an_ended_run_with_a_reserved_ledger_row_is_settled_from_its_run ----
panicked at crates/ax-orchestrator/tests/budget_ledger.rs:573:5:
assertion `left == right` failed: [LedgerRow { run_id: "c215e22c…", attempt: 1, reserved_usd: Some(2.0), reported_usd: None, kind: "reserved", … }]
  left: "reserved"
 right: "reported"
test result: FAILED. 0 passed; 1 failed
```

**Green.** `budget_ledger` (13 passed):
- the older binary's run reads `reported` 0.5;
- the run cancelled before it started reads `unknown`;
- the day limit's `used` is 2.5 (0.5 reported plus the 2.0 reservation of unknown cost), and `reservedUsd` is 2.0.

## RD-5. A replay can never run on Claude Code

**Cause.** orch/exec.rs:877-899: a replay drops every grant, forces `gitPush` and `deploy` off, and then sets `must_enforce` (:894) when the runtime cannot enforce the git or deploy restriction. Claude Code cannot, so every replay on it ended `failed` with "blocked: this runtime cannot enforce …". `ax run replay` had no `--accept-unenforced`, and MCP `runReplay` did not take `acceptUnenforced`. A replay also withheld every `executionPolicy.env` variable (:915). The stand-in log of `record-e2e.sh` shows step 11 as `failed (expected completed): UNEXPECTED`.

**Rule (SPEC-05 X15: "A replay never uses a git or deploy grant, and uses network only when the person who asks for the replay passes it"; X15/SPEC-06: `--accept-unenforced` is an operator's one-run acceptance).**
- A replay uses none of the agent's grants by itself. On a runtime that cannot enforce the agent's restrictions, it is blocked as a run without grants is.
- The person who asks for the replay can accept that for this replay only: `ax run replay --accept-unenforced`, or MCP `runReplay` with `acceptUnenforced: true`. This takes the operator gate `AcceptUnenforced` and is audited as `run.accept_unenforced`, as for a manual run.
- Push and deployment stay off whatever is accepted: `gitPush` and `deploy` are forced false, and `grantsUsed` never holds `git` or `deploy`.
- **Env:** a replay passes the variables the agent holds `env:` grants for only when the person who asks for the replay accepted. Without that, it passes none (as before). That keeps "no grant without the asker's say" (X15). It also lets a replay on Claude Code get what its runs need, such as `CLAUDE_CONFIG_DIR` in `record-e2e.sh`. The snapshot lists them under `envPassed` and `grantsUsed` (`env:<NAME>`).

**Fix.**
- orch/exec.rs: `must_enforce` is removed, and the acceptance applies to a replay. Env follows the rule above.
- `runs::replay_accepting` (`runs::replay` delegates with `false`) stores `accept_unenforced` and audits the acceptance. `exec::Start::Replay` has a new `accept_unenforced` field.
- cli: a new `--accept-unenforced` flag on `ax run replay`. `run_operations` adds `Operation::AcceptUnenforced`, and `CLI_CALL_SITES` has a new row `run replay … --accept-unenforced`.
- srv: `ARGUMENT_TAKERS` `acceptUnenforced` is taken by `runStart` and `runReplay`. The tool description and the property description say so. The admin contract fixture `orchestrationContract.json` is updated.
- The MCP `CALL_SITES` row of `runReplay` is unchanged: the acceptance gate is the generic one `tool_as` applies for `acceptUnenforced`, as for `runStart`.

**Red** (HEAD's `must_enforce` and env rule put back, with the new flag present):

```text
---- rd5_a_replay_runs_with_accept_unenforced_and_rd2_never_on_a_replica ----
panicked at crates/ax-cli/tests/orchestration_fixes.rs:328:5:
  "state": "failed",
  "triggerKind": "replay",
  "error": "blocked: this runtime cannot enforce the network restriction, the filesystem restriction, the git restriction, the deployment restriction",
  left: String("failed")
 right: "completed"
```

**Green.**
- `rd5_…`:
  - Without the acceptance, the replay is blocked, naming what is missing.
  - With `--accept-unenforced --json`, it is `completed`, with `replayOf` set and the stand-in run once more.
  - Its snapshot has no `"gitPush":true` and no `"deploy":true`, and the audit has `run.accept_unenforced`.
  - On a Replica it is refused (RD-2).
- `grants::a_replay_never_uses_a_git_grant` (extended):
  - Without the acceptance it is still blocked, naming git and deploy.
  - With `replay_accepting(…, true, …)` it completes with `grantsUsed: []` and `gitPush`/`deploy` false, and the acceptance is audited.
- `events::a_replay_uses_the_original_agent_and_never_pushes_or_deploys` asserted HEAD's rule (a weak runtime may not replay even when a person accepts). It now asserts the new rule: without the acceptance the replay is blocked naming deployment; with `replay_accepting(…, true, …)` it completes, and its snapshot has `gitPush` and `deploy` false.
- `grants::a_replay_gets_no_variables_and_reads_its_sealed_grants` (unchanged) still passes: a replay without the acceptance gets no variables.

## RD-6. `ax agent run` exits 0 when the run ends failed, blocked, budget_exceeded or timed_out

**Checked, not a defect.** No spec or document sets the exit code of a run that ends badly.
- SPEC.md: its only "exit codes" mention (:165) is about the fake vendor binaries in the test plan.
- SPEC-05, SPEC-06 and SPEC-07: no "exit" or "non-zero" rule.
- `site/src/content/docs/reference/cli.md` and `guides/agent-orchestration.md`: they document exit codes for other commands (`ax sync`, `ax db check`, `ax ship --ci`, `ax policy doctor`) but not for `ax agent run` or `ax run replay`.
- The command prints the run's state and error.

Below the bar. Nothing was changed. It is listed in the pink gate for the owner: a script that needs the outcome reads `--json` `state` today.

## Docs changed

- `site/src/content/docs/guides/agent-orchestration.md`:
  - module off: a read shows what is stored and creates, changes or upgrades nothing, also in `~/.ax`; an older store is read through a private copy; only a missing table reads as empty; stopping work changes the store;
  - upgrade notes: while off, the reads show the stored runs, agents and schedules, and nothing adds a table or column or records a step;
  - Replica: `ax agent run` / `ax run replay` without `--no-wait` and `ax schedule serve --once` are refused on a Replica or an unreadable role;
  - ledger: how an ended `reserved` row is counted;
  - replay: `--accept-unenforced` / `acceptUnenforced`, the env rule, push and deploy stay off.
- `site/src/content/docs/reference/cli.md`: the `ax run replay … --accept-unenforced` example, and a paragraph on replay, the Replica refusal and reads while the module is off.
- `docs/reference/cli*` does not exist in this repository. The CLI reference is the site page above.

## Gates

Counts are from the fresh run after the RD-1 follow-up. All with `--target-dir target-fix` and `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 AX_SKIP_WEB_BUILD=1`.

| Gate | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| clippy `-D warnings --no-deps --all-targets`, `-p ax-orchestrator -p ax-mcp -p ax-policy -p ax-usage` | clean |
| clippy ax-cli, slim + `orchestration` | clean |
| clippy ax-cli, slim without `orchestration` | clean |
| `cargo test --no-fail-fast -p ax-orchestrator -p ax-mcp -p ax-policy -p ax-usage` | 2305 passed, 1 failed, 5 ignored (99 targets). The one failure is the known root-only `ax-policy agents::tests::a_policy_file_that_cannot_be_removed_is_named`. |
| ax-cli slim + `orchestration`: `--bin ax` | 310 passed |
| ax-cli `--test orchestration_parity` | 28 passed |
| ax-cli `--test orchestration_fixes` (new) | 5 passed |
| `npm test` (crates/ax-admin/web-ui) | 657 passed |
| `npx tsc --noEmit -p .` | clean |

The Playwright story for RD-3 was not run (no e2e and no `vite build` in this slice).

## Pink gate (below the bar, noticed during the fix)

| # | Finding | Where |
|---|---|---|
| FB-P1 | A run that never started (cancelled while queued, or blocked before its start) counts its reservation as unknown spend until its period ends. The spec text ("else reserved") says so; the owner may prefer such a run to count $0. | orch/runs.rs `SPENT_SQL` |
| FB-P2 | `ax agent run` / `ax run replay` exit 0 for a run that ended failed, blocked, budget_exceeded or timed_out (RD-6). | cli `run_agent`, `RunCommand::Replay` |
| FB-P3 | The RD-2 refusal is an `Error::Disabled`, so its text starts "orchestration is off: this node is a Replica…". This is the wording `run_once` already had. | orch/error.rs `Disabled` |
| FB-P4 | While the module is off, a read of a store an older ax wrote copies its `orch_*` tables into memory once per command or MCP call. A very large run history makes such a read slower until the module is turned on once. | orch/schema.rs `stored_view` |

# Part 2: D1 and the Windows CI failures

Date: 2026-12-07. On top of part 1 and slice 12-G, uncommitted. ax MCP unreachable (connect timeout), Mode: DEGRADED; the CLI preflight ran once. Builds: `--target-dir target-dev`, `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 AX_SKIP_WEB_BUILD=1`, ax-cli only with the slim set (`--no-default-features --features "minimal-grammars mimalloc replication orchestration"`). The Windows failures are in `windows-ci.md`.

## D1. Leaving a list page while its list loads sent the user back to it

- Finding: `browser-pass.md` D1. The story "focus lap: …" opened `#/shared/rules` and then `#/shared/skills`, and ended on `#/shared/rules/author-skill-rule`.
- Cause: `replace` in `ui/Shell.tsx` (the first-row opener of `useFirstRow`) checked `routeRef.current.page`, the route React last rendered. A change of page is applied inside a view transition (`transition(() => setHash(next))`), so for a moment the address already names Skills while Rules is still the rendered, active page. When the Rules list finished loading in that moment, Rules opened its first row with `history.replaceState` over the new address.
- Fix:
  - `ui/pages.ts:232-242`, new `firstRowAddress(liveHash, page, item, pages)`: the address a page's own first-row opener may write, or `null`. It reads the live address: only when the live address is on that page, and does not already name that row, is the row written.
  - `ui/Shell.tsx:223-229`: `replace` calls it with `window.location.hash` (and the visible pages through a ref). The rendered route no longer decides.
- Red first (unit): `ui/pages.test.ts:195`, "a page that opens its first row after the user has left it does not take the address back (D1)". It was written against a first version of `firstRowAddress` with the old rule (the rendered page decides), and failed:
  ```
  not ok 18 - a page that opens its first row after the user has left it does not take the address back (D1)
    Expected values to be strictly equal:
    + '#/shared/rules/author-skill-rule'
    - null
  ```
  With the fix: 18 of 18 in `pages.test.ts`.
- Story: `e2e/admin.spec.ts:1072`, "leaving a page before its list loads keeps the new address", after the focus lap story and before the server-stopping last story. It slows the view transition to 1 s (a stub of `startViewTransition`), holds the `ax_rules` list until the user has left Rules for Skills, then lets it answer inside the transition. It records every address the page takes (`replaceState` and `hashchange`), because the Skills page opening its own first row afterwards would hide a Rules address in between. It checks: the address inside the transition is `#/shared/skills`; Skills then opens its first row; no address after leaving names another page.
- Red first (story): the UI built with the old `replace` (`routeRef.current.page !== page`), the rest unchanged:
  ```
  ✘ e2e/admin.spec.ts:1064:1 › leaving a page before its list loads keeps the new address
    Expected pattern: /#\/shared\/skills$/
    Received string:  "http://127.0.0.1:7099/#/shared/rules/author-skill-rule"
  ```
  (The story stood at line 1064 in that run.) A first version of the story checked only the final address and passed against the old code: the Skills page's own first-row open writes the Skills address afterwards. That is why the story records every address.
- Green: the same story with the fix, in every full run of `admin.spec.ts` below.

## Stale assertions found once D1 no longer stopped the focus lap story (test defects, fixed)

The focus lap story had not run past D1 in phase 12 (`browser-pass.md`, runs 3 to 7). Past it:

- T3, `e2e/admin.spec.ts:1012-1021` and `:1037-1039`: the story expected the bare accent (`rgb(185, 255, 106)`, then `rgb(77, 170, 252)` for the `vscode` accent) inside the lap's gradient. Since `9ceac246` ("thin lines, quiet light", `styles/shell.css`) the head of the light is `color-mix(in srgb, var(--accent) 55%, var(--field-line))`, which the browser serialises as `color(srgb …)`. The step now resolves that same mix through a probe element and expects it in the gradient, and expects another value after the accent changes (F6: the light follows the accent). The final focus border (`--stg-accent-text`) is still the bare accent; those two checks are unchanged.
- T4, `e2e/admin.spec.ts:985`: after a reload the story pressed Ctrl+K while the app was still loading ("no Connections dialog" is also true then), and the palette never opened (1 run). It now waits for the main navigation first.

## FB-P5. A palette Enter that reached another element (pink gate)

- `e2e/admin.spec.ts:331-337` ("F1-F3, modes"): in 3 of about 15 runs of the first stories, Enter after typing in the palette did nothing. The palette stayed open with the skill selected, so the key reached another element. It is not the address logic (`replace` never changes the page, and only a page change moves the focus to `main`). The cause is not found.
- The step now presses Enter on the search field itself (`find.press('Enter')`), which keeps what the story checks (the palette finds a skill by name and opens it). Whether something takes the focus from an open palette is left open for the owner.

## Part 2 gates

| Gate | Result |
|---|---|
| `cargo fmt --all -- --check` | clean |
| clippy `-D warnings --no-deps --all-targets -p ax-orchestrator -p ax-mcp` | clean |
| `cargo test --no-fail-fast -p ax-orchestrator -p ax-mcp` | 1264 passed, 0 failed, 1 ignored (89 targets); the 7 Windows-failing tests pass on Linux |
| `npm test` (crates/ax-admin/web-ui) | 658 passed, 0 failed |
| `npx tsc --noEmit -p .` | clean (also `-p tsconfig.tools.json`, which covers `e2e/`) |
| `cargo check --target x86_64-pc-windows-msvc -p ax-orchestrator --tests` | not possible here: C build scripts (`ring`, `libsqlite3-sys`) need the MSVC tools and headers |
| `admin.spec.ts` (full file, after `npx vite build` and `cargo build -p ax-admin`) | 29 of 29 passed in 4 full runs with the final spec. One more run stopped at the known A6/E9 flake (`browser-pass.md` F1). |

`crates/ax-admin/web-ui/test-results` was removed; evidence 07 to 11 had no changes to restore.

## Part 3: defects found by the 12-H mutation triage and the 11-P5 follow-up

### RD-7. The redactor let three kinds of secret through (real defect: secret leak)

Found by triaging the surviving mutants of `crates/ax-utils/src/redact.rs` (103 tested, 27 missed).

- (a) `Authorization: Basic <base64>` inside a quoted curl header (`-H "Authorization: Basic …"`) was kept: the marker began with a quote and was not recognised.
- (b) A credential query parameter other than `password`, `token` or `api_key` was kept (`?page=1&client_secret=…`).
- (c) `Authorization:Bearer <token>` with no space after the colon masked the scheme word and kept the token.
- Fix: leading quotes are stripped before the marker check, `Bearer`/`Basic` glued to the colon stays a marker, and query strings are redacted per parameter (each secret-key value becomes `[redacted]`; other parameters, `#` fragments and quotes stay). A closing quote, bracket, comma or semicolon after a marked value is kept.
- Tests: 4 new unit tests in `redact.rs`; `crates/ax-utils/tests/redact_mutants.rs` (17 tests from the triage). Of the 27 missed mutants, 26 are now killed; 1 is equivalent (`redact.rs:296:16`) and 1 timed out because the mutant hangs (`291:29`).
- Docs: `guides/memory.md` and `guides/mcp-quality.md` list the quoted header and the query parameters.

### RD-8. ax-memory writes beside another writer failed at once (real defect: unmet spec requirement)

- A deferred transaction that reads before it writes fails with `database is locked` at once when another connection holds the write lock; the busy timeout does not apply. Affected: `brain.rs` `capture_graph_episodes`, `turns.rs` `prune_turns` and `link_turn_conversations` (an UPDATE of `memories` fires the FTS trigger, which reads first on a cold connection).
- Fix: these use `BEGIN IMMEDIATE`; `store.rs` `delete_with_dependents` too, as hardening.
- Tests: `crates/ax-memory/tests/write_wait.rs` (7 tests). Before the fix 3 were red in 3 of 3 runs; after it all pass.
- Left open (pink gate): the public `capture_graph_episodes_on` takes the caller's connection; a caller that wraps it in a deferred `BEGIN` keeps the hazard.

### 12-H tests with no defect

- `crates/ax-orchestrator/tests/gate.rs`: 4 tests for the gate mutants (9 missed of 59, all killed).
- `crates/ax-orchestrator/tests/budget_mutants.rs`: 15 tests for the ledger and limit mutants (41 missed of 112 plus a re-run of 34, all killed). A reservation exactly at a money limit fits; the spec is silent and code and test agree. `PeriodLimits::limits_money` has no caller (dead code).

### Other changes in this batch

- `record-e2e.sh` step 11: the replay passes `--accept-unenforced`, which the command needs for a run whose limits were not enforced.
- The revision notes of SPEC-09, SPEC-10 and SPEC-11 record the owner's approval of 2026-12-07.

### Part 3 gates (`gates.sh`, then `cargo test -p ax-utils -p ax-memory`)

| Gate | Result |
|---|---|
| fmt, clippy (3 runs) | clean |
| Rust tests (ax-orchestrator, ax-mcp, ax-policy, ax-usage) | 2334 passed, 1 failed: `ax-policy agents::tests::a_policy_file_that_cannot_be_removed_is_named`, which fails only as root |
| npm test, tsc, vite | 658 passed; clean; built |
| `ax version` | `ax 2026.3.0 (headless)` |
| e2e orchestration-views / orchestration / modules / admin / workflow-designer | 84 / 30 / 3 / 29 / 62 passed |
| feature-check, feature-smoke | 0, 0 |
| ax-utils, ax-memory | all passed except `folder_sync s7_unreadable_files_and_folders_keep_their_memories`, which fails as root (`chmod 0` does not stop root): environment |

### 12-H fence group (no defect)

- cargo-mutants on `events.rs` `fence_parts`, the `runs.rs` ledger view, replay, prune and note, and `workflow.rs` website schedules, workflow agent runs and `step_fenced`: 72 mutants, 35 missed, 32 caught, 3 unviable, 2 timeouts.
- 6 of the 35 are also in the ledger group and are counted there. Each of the other 29 ran alone against the full ax-orchestrator suite: 15 were caught, 14 were not.
- `crates/ax-orchestrator/tests/fence_mutants.rs` (9 tests) kills all 14. `events.rs:823` (`!=` to `==`) was checked again in the main tree: 2 of 9 red with the mutant, 9 of 9 green without it.
- The 2 timeouts (`workflow.rs:2047`, `step_fenced` returning `Ok(true)` or `Ok(false)`) hang: `advance` repeats a step forever or no node ever moves. A hang is a detection.

### Final gate run (`gates.sh` on `ff349f41` plus `fence_mutants.rs`, then `cargo test -p ax-utils -p ax-memory`)

| Gate | Result |
|---|---|
| fmt, clippy (3 runs, including ax-cli with and without orchestration) | clean |
| Rust tests (ax-orchestrator, ax-mcp, ax-policy, ax-usage) | 2343 passed, 1 failed: `ax-policy agents::tests::a_policy_file_that_cannot_be_removed_is_named` (root only) |
| npm test, tsc, vite | 658 passed; clean; built |
| `ax version` | `ax 2026.3.0 (headless)` |
| e2e orchestration / modules / workflow-designer | 30 / 3 / 62 passed |
| e2e orchestration-views | 83 passed, 1 failed (12-P5); run again twice: 84 of 84 both times |
| e2e admin | stopped after 9 passed, 1 failed (12-P4); run again twice: 15 passed and 1 failed (12-P6), then 29 of 29 |
| feature-check, feature-smoke | 0, 0 |
| ax-utils, ax-memory | all passed except `folder_sync s7` (root only, environment) |

The code under test did not change during the run (`fence_mutants.rs` is byte-identical to the file the fence subagent checked); only evidence text was edited.

### Flakes of the final run (pink gate)

- 12-P4. `e2e/admin.spec.ts:476` ("links"): a `locator.click` ran out the 30 s test time. 1 in 3 runs of the file.
- 12-P5. `e2e/orchestration-views.spec.ts:1707` ("08 scenario 10"): after a connect the header still named the previous connection after 20 s (`Alpha views` for `Alpha reader`). 1 in 3 runs.
- 12-P6. `e2e/admin.spec.ts:953` ("focus lap"): the focused field's box was 14 px lower after the lap than before it (`29.14` to `43.14`), in the step the 12-P3 fix made wait for a stable box. Something above the field still moves the layout after the box was stable. 1 in 3 runs.
- No product code changed since the previous gate run, where all three stories passed. None meets the bar for a real defect; the cause of each is left for the owner.
