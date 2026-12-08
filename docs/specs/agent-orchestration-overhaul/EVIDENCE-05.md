# EVIDENCE-05: execution, context and security

Spec: [SPEC-05.md](SPEC-05.md) · Plan: [PLAN-05.md](PLAN-05.md)

Base: `8216255e` (end of phase 04). The slices are these commits:

| Slice | Commit | Content |
|---|---|---|
| 05-A | `e08d14c8` | One redactor at the storage boundary |
| 05-B | `4e70fbfb` | Fenced worker writes, cancel wins, stranded runs gated again, logs in batches |
| 05-C | `4caff5c4` | Vendor at queue time, prompt on stdin, the process group stopped on every way out, worktree cleanup |
| 05-D | `646eb00a` | Run token, operation gate, remote scope and actor |
| 05-E | `147a634d` | Grants on the agent, child environment, untrusted input |
| 05-F | `3ad7a220` | Run context from the preflight engine, sealed manifest, replay modes |
| 05-G | `aafb3d96` | Leak suite over answers and exports, `runSnapshot` on the remote tool |

The review rounds are `67f114d5` and `1625d1b6` (round 1), `8d242f76` (round 2), `94ba0ef2` (round 3), `5187d155` (round 4), `4b5a708a` (round 5), `cee9a360` and `38004795` (round 6), and `ca4690fb` (round 7). Round 8 found nothing. Everything was built in this cloud container under the owner's "Allow all". The slim `ax-cli` is the headless build (`--no-default-features --features "minimal-grammars mimalloc replication"`). Nothing was published or deployed.

## Tests

| Suite | Result |
|---|---|
| `cargo test --no-fail-fast -p ax-orchestrator -p ax-mcp -p ax-utils -p ax-usage -p ax-policy` | **1863 passed, 1 failed** (one fresh run on `ca4690fb`, the code the last review round read). The failure is `ax-policy` `a_policy_file_that_cannot_be_removed_is_named`. It predates this phase and fails because the container runs as root, so a read-only folder does not stop a delete. |
| `cargo clippy --all-targets -D warnings` on ax-orchestrator and ax-utils | clean (`ca4690fb`) |
| clippy on ax-mcp and the slim ax-cli | stopped by the clippy error in `ax-neural` (`drop` of a non-`Drop` value). It is outside this phase. The phase 05 files have no clippy warnings in the output that was produced. |
| Slim `ax` build | compiles (`ca4690fb`); smoke-05 below ran on this binary |

One full run on `5187d155` had two service timeouts, `l3_a_long_run_does_not_delay_the_scheduler` and `l11_a_slow_preparation_keeps_its_lease`, waiting 20 s for a run to finish while the machine was loaded. The service tests then passed 3 times alone (7.3 s each). The next full run, on `4b5a708a` (the same code; that commit changed only Markdown), gave 1861 passed with only the known failure. Neither test touches the round-4 change on its run path. They are timing-sensitive under load.

New test files:

| File | Scenarios |
|---|---|
| `crates/ax-orchestrator/tests/leaks.rs` | 1 (store): ten secret shapes, including a realistic multi-line private key that the vendor prints from its own file. Every text cell of every `orch_*` table is scanned: 0 matches. Also checks that a quoted key header does not hide the reported cost (review round 2). |
| `crates/ax-mcp/tests/leaks.rs` | 1 and 22 (answers and exports): 14 read actions on the remote tool (project admin key) and on the local tool, the YAML export, every vendor export and the policy file. 0 matches, and `[redacted]` is in the run answer and the snapshot prompt. |
| `crates/ax-orchestrator/tests/fence.rs` | 2–6, 11, 13, 14: a stale worker writes nothing; fault injection in `create_run`, `retry` and recovery; a renewed lease is not taken; a stranded `pending` run is gated again; cancel wins; `not_before`; a stored `paused` run; 20,000 log lines from two streams with contiguous sequence numbers; a failing log store fails the run |
| `crates/ax-orchestrator/tests/process.rs` | 7–10, 12: a vendor without a runtime is refused at queue time; a slow context (3 × the lease) keeps the lease; the prompt goes through stdin only, and a 1 MB context arrives whole; the process group is gone after a cancel, a timeout, a dropped task and an error return; only kept worktrees are left after 5 runs, and prune removes them |
| `crates/ax-orchestrator/tests/gate.rs` | 15–17: the gate matrix (every operation against every identity); the run token; a run with its variables unset is still a run, and its emitted event is caused by it at depth 1; a borrowed `AX_RUN_ID` of a finished run names no run (with and without its own process group); outside a run the owner is the owner |
| `crates/ax-orchestrator/tests/grants.rs` | 18–20: a grant lets a scheduled run start, and only an operator adds one; a replay never uses a git grant; the child gets only granted variables; an event payload cannot grant; a replay gets no variables and reads its sealed grants |
| `crates/ax-orchestrator/tests/manifest.rs` | 22–24: a failed context is recorded and fails a run that requires it; the manifest is sealed, its hash computes again, and prune removes it; `original` and `latest` replay; no text promises a reproducible output |
| `crates/ax-mcp/tests/run_context.rs` | 22, 25: the rules an agent names reach its context; a broken index is an error; ten run contexts leave preflight and the store alone |
| `crates/ax-mcp/tests/run_gate.rs` | 16 on the policy interface: a run cannot enable an agent through `ax_policy_manage` |
| `crates/ax-mcp/tests/one_registry.rs`, `remote_admin.rs` | 21: a remote credential changes project agents only, as itself; grants are policy only and a change is audited; orchestration changes are audited as the credential |

### RED before GREEN

Every new test was seen failing before its fix, either on the base or with the fix switched off (a mutant). Each mutant was undone from a backup, and `git status` was checked afterwards.

| Test | RED on | Failure seen |
|---|---|---|
| store leak scanner | `8216255e` | Secrets in the prompt, output, error, snapshot, logs, run events, event payload and audit detail |
| store leak scanner | redactor switched off | 140 leaks |
| store leak scanner, realistic key | per-line redaction (no `KeyBlockLines`) | The key body was stored |
| fence: retry delay, cancel wins, token raise on a person's end | each fix switched off | Its test failed |
| process: drop-guard kill, worktree removal, early lease renewal | each fix switched off | Its test failed |
| gate: a run with its variables unset | process-group detection switched off | Classified as the owner |
| gate: three 05-D mutants (run identity, remote scope, remote actor) | each switched off | Its test failed |
| grants: run-time grant, operator check, env grant check | each switched off | Its test failed |
| run context: named rules | the named-rule step removed | Both affected tests failed |
| round 1: policy gate (`run_gate.rs`) | gate switched off in `ax_policy_manage` | The run enabled the agent |
| round 1: borrowed run id | `AX_RUN_ID` trusted without `is_active` | A finished run's id was taken |
| round 1: grants kept in the snapshot | grant names redacted | `original` replay failed on `env:` grants |
| round 1: replay environment | replay given the agent's variables | The replay child saw `REPLAY_KEY` |
| round 1: stranded run without a runtime | runtime check removed from the re-gate | The run was queued |
| round 1: lease re-check in recovery | re-check removed | A renewed lease was taken |
| round 2: `a_quoted_key_header_does_not_hide_the_cost` | the round-1 reader (cost read after key-block redaction) | No cost, and the run completed past `maxCostUsd` |
| round 2: borrowed id in its own process group | the leader's `AX_RUN_ID` trusted | The finished run's id was taken |
| round 3: `a_leader_run_id_is_trusted_only_when_the_store_says_so` | a store error treated like "no tables" | The unit test failed |

### Real binary (smoke-05)

[`evidence/smoke-05.sh`](evidence/smoke-05.sh) ran the slim `ax` with a fake vendor. The log is [`evidence/smoke-05.log`](evidence/smoke-05.log).

- **S1.** A run whose prompt, output, stderr and failure carry the ten secret shapes. `ax run show --json`, `ax run snapshot --json`, `ax run logs`, `ax agent export` and `ax agent export --vendor claude` hold 0 secrets. `[redacted]` is in the output, the snapshot prompt and 24 log lines. The snapshot has 20 keys. A snapshot of an unknown run is an error, not an empty answer.
- **S16.** Inside the run, with `AX_RUN_ID` and `AX_RUN_TOKEN` unset:
  - `ax event emit` works, and the event is caused by the run at depth 1.
  - `ax policy enable agent:helper`, `ax run kill-switch off`, `ax run approve <own id>`, `ax agent enable helper` and `ax run budget --clear` are each refused with exit 1 and audited as `run:<id>`.
  - `ax run kill-switch on` succeeds.

The S1 run ends `cancelled`, because S16 turns the kill switch on while it is still running.

### Preflight cost (scenario 25)

Ten run contexts wrote no row anywhere in the project database. An interactive preflight was the same before and after: 5,869 tokens and 18,785 characters both times. Each run context took about 0.28 s.

## Review rounds

| Round | Reviewer | Findings | Fixed |
|---|---|---|---|
| 1 | independent read-only subagent, slices 05-A to 05-G | 9 | 9 (`67f114d5`) |
| 2 | independent read-only subagent, the round-1 fixes | 3 | 3 (`8d242f76`) |
| 3 | independent read-only subagent, the round-2 fixes | 1 | 1 (`94ba0ef2`) |
| 4 | independent read-only subagent, the round-3 fix and the whole local gate | 2 (minor) | 2 (`5187d155`) |
| 5 | independent read-only subagent, the round-4 fix | 1 (minor: the guide's wording) | 1 |
| 6 | independent read-only subagent, the round-5 fix and all phase 05 docs against the code | 4 (1 major, 3 minor) | 4 |
| 7 | independent read-only subagent, the round-6 fixes | 3 (1 major, 2 minor) | 2; the major one is open (Windows, see below) |
| 8 | independent read-only subagent, the round-7 fixes (read-only WAL access, the parameter check, the docs) | **0** | — |

Round 1 fixes:
1. **A run could change agents through the policy tools.** `ax_policy_manage` for agents, and `ax policy enable|disable agent:<id>`, go through the same gate as `ax agent`.
2. **A run could borrow another run's id.** A run is found by its token first, then its process group or job. `AX_RUN_ID` counts only while that run is active.
3. **A private key printed line by line was stored.** Each output stream redacts a key block whole (`ax_utils::redact::KeyBlockLines`).
4. **An `original` replay failed for an agent with an `env:` grant.** The snapshot redacted grant names. Grant names now stay readable, and `store_snapshot` redacts the snapshot itself.
5. **A replay got the agent's variables.** It now gets none.
6. **A stranded run was queued even when its runtime was gone.** It is blocked, naming the missing runtime.
7. **Recovery could take a lease renewed between its select and its update.** The update checks the lease again.
8. **A run token came from a non-cryptographic source.** It is 32 bytes from `getrandom`.
9. **The leak tests used a weak key fixture.** They use a realistic key, printed by the vendor from its own file.

Round 2 fixes:
1. **The key-block redaction hid the cost** (a budget bypass). The cost is read from the raw stdout in memory. Only the log lines pass `KeyBlockLines`, the stored output passes the full redactor, and the failure detail is taken from the redacted stderr.
2. **An unused import** broke clippy.
3. **A process-group leader's `AX_RUN_ID` was trusted without a check.** It is checked with `is_active`.

Round 3 fix:
1. **A store error fell back to the unchecked leader id.** `leader_run` decides from the store's answers. Without orch tables, the leader's id is all there is. With them, it must name an active run. Any error gives a run with an unknown id, which is still refused every operator operation.

Round 4 fixes:
1. **Windows: a store error in the job check gave the owner.** A failed table or active-run lookup now gives a run with an unknown id.
2. **Unix: a store error in the group check could give the owner** when the group leader named no run, for example after the leader was reaped and the remaining members cleared `AX_RUN_ID`. The error is remembered, and the result is a run with an unknown id. `a_store_that_cannot_be_read_is_never_the_owner` uses a closed store; it fails with the round-3 code. The cost: while the store cannot be read, the owner may only read and stop, and trying again works. The guide says so. The Windows branch was checked by reading: `cargo check` for the Windows target cannot build `libsqlite3-sys` in this container.

Round 6 fixes:
1. **Major: on Windows, `ax settings` found a run from its variables only.** `ax settings` used `detect_without_store`, which on Windows cannot see the run's job. A run that cleared both variables could change the `orchestration.*` settings. `ax settings` now opens the project store when there is one and uses `detect_local`, like every other interface. A store that exists but cannot be opened gives a run with an unknown id. `a_project_store_that_cannot_be_opened_is_never_the_owner` fails when that case gives the owner. The Windows path itself is checked by reading only.
2. **The guide's gate table had a column for a remote client key**, which is never offered the orchestration tool. The column is gone, and the guide says so.
3. **A run with an unknown id could emit an event with no cause**, at depth 0, which resets the loop guard. It may now only read and stop; `ax event emit` is refused with "try again once the project store can be read". `a_run_with_an_unknown_id_emits_no_event` fails without the change.
4. **This evidence overstated the Windows check** (row 09 and deviation 3 are corrected), and the guide now says the Windows paths have not been tested on Windows.

Round 7:
1. **Open (major, Windows only): a Windows run is found only from inside its own project.** On Windows, a run is found by its job, through the active runs of the store of the project at the current directory. A Windows process that unsets both variables and runs `ax` from another directory, where there is no store or the store does not hold its run, is taken for the owner. It can then change the machine-wide `orchestration.*` settings or another project's orchestration. Unix is not affected: the process group is checked without the store. A fix needs a machine-wide record of active runs, for example in the global database, that the Windows check reads. That Windows path could not be compiled or run here, so it was not built. The guide states the limit. **The owner decides.**
2. **Fixed: `ax settings get` opened and could migrate the project store.** `ax settings` asks who it is only for a change of an `orchestration.*` setting. For that, it opens the store read-only, without migrations, with a 5 s lock wait. A store that cannot be read refuses the change with its own message ("the project store cannot be read …"), not "an agent run cannot …". `a_project_store_that_cannot_be_opened_is_never_the_owner` checks the message, and checks that `get` and a non-orchestration `set` work with a broken store.
3. **Fixed: the refusal for a run with an unknown id named only a store error.** It now also names a run that is no longer active, and the module doc says `run-self` needs a known run.

The loop ends here: round 8 found no defects. It checked that a read-only connection reads a WAL store while another process writes, that no non-orchestration setting needs the gate, that the parameters `ax settings` checks are the ones it applies, and the guide and this evidence against the code.

## Plan rows

| Row | State | Evidence or reason |
|---|---|---|
| AOO-05-01 | ticked | The store leak scanner: 0 matches over every column of every `orch_*` table; RED on the base. `crates/ax-orchestrator/src/redact.rs` is removed, and the redactor is `ax_utils::redact`. |
| AOO-05-02 | ticked | `a_stale_worker_writes_nothing`: snapshot, log, finish, cancel and retry by the stale worker are refused, and the row is unchanged. The error is `StaleWorker`, not `Fenced` (deviation 1). |
| AOO-05-03 | ticked | `a_failure_inside_create_retry_or_recovery_leaves_nothing_half_done`, `a_renewed_lease_is_not_taken` |
| AOO-05-04 | **not ticked: deviation** | A stranded `pending` run is gated again (`a_stranded_pending_run_is_gated_again`, `r4_stranded_runs_never_skip_their_gates`). A run whose gates refuse is `cancelled` with `blocked: <reason>`, because there is no `blocked` state. **The owner decides.** |
| AOO-05-05 | ticked | `cancel_wins_when_it_came_first` |
| AOO-05-06 | ticked | `a_vendor_without_a_runtime_is_refused_when_queued`: no run in `preparing`, one space in the message |
| AOO-05-07 | ticked | `a_slow_context_keeps_the_lease_and_nothing_blocks`; `grep -n "std::process::Command" crates/ax-orchestrator/src/exec.rs` returns nothing |
| AOO-05-08 | ticked | `the_prompt_goes_through_stdin_only` (argv and environment hold no prompt; 1 MB context whole) |
| AOO-05-09 | **not ticked: Unix only** | `the_process_group_goes_on_every_way_out` passes on Linux. On Windows, only `ax_utils::group` (the job object) was type-checked for `x86_64-pc-windows-msvc`, through a copy in a scratch crate. The Windows code in `ax-orchestrator` (the job lookup in `gate.rs`, the job fields and `taskkill` in `exec.rs`) has never been compiled for Windows: `libsqlite3-sys` cannot be built for that target in this container. Nothing ran on Windows. |
| AOO-05-10 | ticked | `logs_are_stored_whole_in_batches` (20,000 rows, contiguous), `a_log_store_that_fails_fails_the_run` |
| AOO-05-11 | ticked | `only_kept_worktrees_are_left_and_prune_removes_them` |
| AOO-05-12 | ticked | `the_manifest_is_sealed_and_pruned_with_the_snapshot`; replay of a pruned run is refused at request time |
| AOO-05-13 | ticked | `a_run_is_not_claimed_before_its_time`; `Paused` is removed (`a_stored_paused_run_is_interrupted_by_the_schema_step`) |
| AOO-05-14 | ticked | `the_gate_matrix`, `the_run_token_names_the_run_while_it_is_active`. The matrix has a fifth class, `stop` (deviation 4). |
| AOO-05-15 | ticked | `a_run_with_its_variables_unset_is_still_a_run`, `a_run_cannot_enable_an_agent_through_the_policy_tool`, smoke S16; RED on the base |
| AOO-05-16 | ticked | The same gate test checks the emitted event's cause and depth; smoke S16 |
| AOO-05-17 | ticked | `a_grant_lets_a_scheduled_run_start_and_only_an_operator_adds_one`, `a_replay_never_uses_a_git_grant` |
| AOO-05-18 | ticked | `a_remote_credential_changes_project_agents_only_as_itself` (answered without a machine-admin grant, Q5-2) |
| AOO-05-19 | ticked | `orchestration_changes_are_audited_as_the_credential` |
| AOO-05-20 | **not ticked: partly verified** | `the_child_gets_only_granted_variables` covers the environment. Push and deploy need `grants.git` and `grants.deploy`. `fs-destructive` is accepted as a grant, but no permission uses it, so destructive file work is not separated from ordinary writes. |
| AOO-05-21 | ticked | `an_event_payload_cannot_grant` |
| AOO-05-22 | ticked | Both leak tests; smoke S1 over `run show`, `run snapshot`, `run logs` and both exports |
| AOO-05-23 | **not ticked: partly verified** | The context comes from the preflight engine, and `the_rules_an_agent_names_reach_its_context` passes. The acceptance "`AxContext` in `ax-cli` is removed" is not met: `AxContext` stays as the provider that calls the engine. |
| AOO-05-24 | ticked | `a_failed_context_is_recorded_and_fails_a_run_that_requires_it`, `a_broken_index_is_an_error` |
| AOO-05-25 | ticked | `ax run snapshot --json` returns the 17 keys plus 3 from 05-E (20), and the hash computes again (`the_manifest_is_sealed_and_pruned_with_the_snapshot`, smoke S1) |
| AOO-05-26 | ticked | `replay_modes_reuse_or_rebuild_the_context`; a cross-vendor replay is refused naming the `nonInteractiveExecution` cell; the existing replay test is green |
| AOO-05-27 | ticked | `nothing_promises_a_reproducible_output`; the remote `runSnapshot` says "context reproducible" |
| AOO-05-28 | ticked | `run_contexts_leave_preflight_and_the_store_alone`: 5,869 tokens before and after ten runs |

## Deviations

1. **`StaleWorker`, not `Fenced`.** The existing error was kept for a refused worker write.
2. **No `blocked` state.** A stranded run whose gates refuse is `cancelled` with the message `blocked: <reason>`.
3. **Windows is barely checked.** `ax_utils::group` was type-checked for Windows through a copy. The `ax-orchestrator` Windows code was never compiled for Windows. Nothing Windows-specific has run.
4. **A fifth operation class, `stop`.** A stop (cancel, kill switch on) is never refused for any caller.
5. **Worktrees are kept** when the run did not complete and left changes. The spec says "failed"; a cancelled or timed-out run with changes is kept too.
6. **Unsafe code lives in `ax-utils`** (`ax_utils::group`), because `ax-orchestrator` forbids unsafe code. `ax-utils` depends on `windows-sys` on Windows only.
7. **The admin UI has no `keepWorktree` field.** It is set in the agent file.
8. **`setsid` escapes run detection on Unix.** A process that leaves the run's process group, with both variables unset, is taken for the owner.
9. **The CLI's mapping of commands to gate operations** has no test of its own. The smoke run covers it.
10. **Push and deploy need grants.** An existing agent that allowed push or deploy is blocked until an operator adds `grants.git` or `grants.deploy`. This follows X16 over "files without the new keys behave as in phase 04". **The owner decides.**
11. **`fs-destructive` is unused** (see AOO-05-20).
12. **A grant change made through the policy files is audited only when the project has orchestration tables.** No tables are created only for the audit.
13. **The manifest has 20 keys**, not 17: 05-E added the grants used, the variables passed and the variables withheld.
14. **`orch_runs.snapshot` is still written** next to the manifest, so the same body is stored twice per run.
15. **Rules and skills an agent names are marked "always apply"** in its context, so the budget cannot cut them.
16. **The replay matrix cell is `nonInteractiveExecution`.** The spec does not name the cell. Every vendor's cell is `not_verified`, so every cross-vendor replay is refused today.
17. **A replay takes no network grant.** X15 allows one passed by the person who asks for the replay; no such flag was built.
18. **`events::emit` accepts a finished run as cause.** Only the identity of the caller is constrained.
19. **A key block without an `END` line** redacts the rest of the stored text (fails closed).
20. **The remote `runSnapshot` action is new**, for parity with `ax run snapshot`.
21. **`recover_expired_pausing`** is a hidden public function, a test seam for the lease re-check.
22. **`getrandom` 0.3** is a new direct dependency of `ax-orchestrator`. It was already in `Cargo.lock`.
23. **`AxContext` stays** as the provider that calls the preflight engine (see AOO-05-23).

## Limitations and unresolved issues

1. **Four plan rows are open for the owner:** 04, 09, 20 and 23. See the table above.
2. **Open defect, Windows only:** a Windows run is found only from inside its own project (round 7, finding 1).
3. **This is a guard, not a sandbox.** A process that runs as the same OS user can edit `.ax/ax.db` directly (X12).
4. **The site was not built:** there are no `node_modules` in the container. The Markdown was checked by reading.
5. **Clippy for ax-mcp and ax-cli** cannot finish because of the `ax-neural` error outside this phase.
6. **Not production-ready.** The Windows paths have never run, a Windows defect is open, and the rows above are open.
