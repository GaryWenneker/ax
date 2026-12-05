# SPEC-05: execution, context and security

Master spec: [SPEC.md](SPEC.md) (N7–N12) · Plan: [PLAN-05.md](PLAN-05.md) · Previous: [SPEC-04.md](SPEC-04.md)

Status: **approved by the owner on 2026-12-03** ("Approve and build"), with the answers Q5-1 "Check again", Q5-2 "Machine only" and Q5-3 "Orchestrator table": X4, X18 and X20 stand as written. Scope: the owner's instruction "Ga door met fase 05" (2026-12-03), which follows PLAN-05.

## Audit (base `8216255e`)

Of the 28 PLAN-05 rows, none is done, 11 are partly done and 17 are missing. The most important gaps:

| # | Gap | Where | Effect |
|---|---|---|---|
| G1 | A run can approve itself and switch the kill switch off. | The child gets `USER` and `PATH`. `ax run approve` maps to `Access::Execute` and `kill-switch off` to `Access::Author` (`ax-cli` `orch.rs` `run_access`). Only the MCP `orchestration.*` settings check `AX_RUN_ID`. | An agent, or a prompt injected into it, can lift its own gates. |
| G2 | Secrets are stored in plain text. | `orch_runs.output` and `error`, the prompt in the snapshot, event messages and payloads, and audit detail. Only log lines and the context pass the orchestrator's own masker (`redact.rs`). | A token an agent prints is stored and shown. |
| G3 | The prompt is in argv. | `ClaudeRuntime` passes `-p <prompt>`, and the shell runtime passes the env `AX_PROMPT`. stdin is null. | Other users on the machine can read it through `ps`; long prompts hit the argv limit. |
| G4 | Some worker writes ignore the fence. | The snapshot update, `append_log`, the process-group record, `finish` → Cancelled, and the retry from `finish` (`exec.rs`, `runs.rs`). | A worker whose lease was taken over can still write. |
| G5 | Cancel racing a normal exit returns an error. | `finish` tries `Cancelling → Completed`, which `next()` refuses. | The run ends with an error instead of `cancelled`. |
| G6 | Worktrees are never removed, and prune keeps `snapshot_hash`. | `exec.rs` `git worktree add`; `runs.rs` `prune` | Disk fills up; a replay of a pruned run fails late. |
| G7 | Run context is not the preflight engine, and failures are swallowed. | `AxContext` (`ax-mcp` `orchestration_host.rs`) calls `Ax::build_context(description + prompt)` with `.ok()?`. | Agents that name rules and skills do not get them, and a broken index is invisible. |
| G8 | Grants exist only as a CLI flag. | `--accept-unenforced` applies to manual runs only. Scheduled and event runs always get `false`. | A scheduled agent that needs the network can never run. |
| G9 | Remote writes are not scoped, and the audit actor is a fixed string. | Remote `agentSave` saves a global id. `remote/server.rs` passes `"admin"` as the actor. | A project key changes machine-wide agents, and the audit cannot say who did it. |
| G10 | Each log line is one INSERT with `MAX(seq)+1`, and errors are dropped. | `runs.rs` `append_log`; `exec.rs` `let _ =` | It is slow, and lost lines go unnoticed. |

## Decisions

| # | Decision |
|---|---|
| X1 | **One redactor.** The ax-usage redactor (`redact_text`, `redact_json`) moves to `ax-utils` (`ax_utils::redact`), and ax-usage re-exports it. The orchestrator's `redact.rs` is removed. The orchestrator redacts at its storage boundary: every function in `runs.rs`, `events.rs` and `workflow.rs` that writes free text (the columns in the table under "Redaction boundary") redacts before the write. No caller can skip it. A secret is replaced by `[redacted]`. *(Moving the redactor avoids a dependency from the orchestrator on ax-usage.)* |
| X2 | **`Fence`.** A worker write takes a `Fence { run_id, owner, token }`. The UPDATE checks `lease_owner = owner AND fencing = token`, and a write that matches no row is refused with `Error::Fenced`. Writes by a person (cancel, approve, retry, kill switch) are the `*_by_person` functions and take no fence. Every worker write path listed in the audit takes a `Fence`. |
| X3 | **Cancel wins when it came first.** When the process exits while the run is `cancelling`, `finish` stores the output and moves the run to `cancelled`. It never returns an error for this race. |
| X4 | **Stranded runs (AOO-05-04).** A `retrying` run that recovery finds goes to `queued`, as now. A `pending` run was never past its gates, so recovery runs the queue-time gates again (module, kill switch, budget, runtime, approval). If they pass, the run is `queued`. If they refuse, the run is `blocked` with the gate's reason. This replaces phase 03's "cancel after 60 s", which the owner must accept (**Q5-1**). Recovery handles it in its next pass after the lease runs out. |
| X5 | **Vendor before claim.** `create_run` resolves the agent's runtime. A vendor with no runtime is refused at queue time with `failed: no runtime for vendor '<v>'` (one space). The executor keeps its own check as a second line of defence. |
| X6 | **Prompt through stdin.** The runtime writes the prompt and the context to the child's stdin and then closes it. Claude: `claude -p` reads the prompt from stdin, and the instructions go into a 0600 temporary file passed with `--append-system-prompt-file` when the CLI offers it, else through stdin before the prompt. The shell runtime gets the prompt on stdin. `AX_PROMPT` goes away. No prompt text is in argv or the environment. *(How Claude Code reads the instructions is checked against `claude --help` on the build machine before it is built; the fallback is named in the evidence.)* |
| X7 | **Process lifecycle.** The default grace period is 10 s (was 5 s). Unix: SIGTERM to the group, grace, then SIGKILL. Windows: the child is put in a job object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, and a stop closes the job. Every return path of `execute`, errors included, stops the group, through a drop guard. The host marker uses `tokio::process`. *(The Windows path is compiled and tested only in the Windows CI job. This container cannot run it, and the evidence will say so.)* |
| X8 | **Logs in batches.** A per-run writer keeps the sequence in memory, starting from `MAX(seq)` once. It flushes every 200 lines or every 500 ms, and at the end of the run, in one transaction. A flush that fails ends the run as `failed: log store failed: <error>`. |
| X9 | **Worktrees.** When a run ends, its worktree is removed (`git worktree remove --force`, then `git worktree prune`). It is kept when the agent sets `executionPolicy.keepWorktree: true`, or when the run failed and the worktree has changes. In that case the run records the path, and prune removes it after the retention period. |
| X10 | **Prune and replay.** Prune clears `snapshot`, `snapshot_hash` and `output` together. A replay of a run without a snapshot is refused when it is requested, with `run <id> has no snapshot (pruned)`. |
| X11 | **`not_before` and `Paused`.** `claim_within` (one specific run) honours `not_before` too. `Paused` is removed from the state enum, the concurrency count and the claim counts. Nothing ever set it, and the migration step checks that no stored run holds it. Pausing a run is not a feature. |
| X12 | **Run identity.** Every run process gets a run token: 32 random bytes in `AX_RUN_TOKEN`. Only its SHA-256 is stored (`orch_run_tokens`: run id, hash, expiry). It expires when the run ends. A command knows it is inside a run when any of these hold: it has `AX_RUN_TOKEN` or `AX_RUN_ID`; or (Unix) its process group is the recorded group of an active run; or (Windows) it is in the job object of an active run. Unsetting the variables therefore does not leave the run. **Limit, stated in the docs:** a process that runs as the same OS user can still edit `.ax/ax.db` directly. This is a guard against an agent, or a prompt injected into it, using ax's own commands. It is not a sandbox. |
| X13 | **Operation classes.** Every orchestration operation is classed as `read`, `author`, `operator` or `run-self`. `operator`: approve; kill switch **off** (turning it on is a stop, and a stop is never refused); budget set or clear; enable or disable an agent, schedule or the module; grants; schedule changes; accept-unenforced. `run-self`: a run reporting its own events and logs. The gate matrix is local owner (every class), remote project admin key (every class, for its own project only), remote client key (`read`, as today), and run identity (`read` and `run-self` only). A refusal is audited with the run id and the operation. The CLI and the MCP surfaces use the same `gate`. |
| X14 | **Causation from the run identity.** `ax event emit` takes its cause from the run identity of X12, not from `AX_RUN_ID` alone. Depth and self-trigger limits stay as they are. |
| X15 | **Grants.** `grants: {<control>: unenforced-accepted}` is a frontmatter key of the policy agent (orchestration only, never exported, like the keys in SPEC-04 R9). Only an `operator` sets or changes it, on any interface. A save that adds or widens a grant without operator identity is refused. Each change is audited. A grant applies to every trigger: manual, schedule, event and workflow. `--accept-unenforced` stays, as a one-run grant for an operator's manual run. A replay never uses a `git` or `deploy` grant, and uses `network` only when the person who asks for the replay passes it. |
| X16 | **Credentials in the child environment.** The child environment stays an allowlist: `PATH HOME USER LOGNAME LANG LC_ALL TERM TMPDIR SHELL`, the runtime's own variables, and `AX_RUN_ID` and `AX_RUN_TOKEN`. A variable from the parent environment is added only when the agent names it in `executionPolicy.env: [NAME, …]` and holds a grant for it (`grants.env:<NAME>`). Names matching `*_TOKEN`, `*_KEY`, `*_SECRET`, `*PASSWORD*` or `AWS_*` need that grant. Push, deploy and destructive file work need `grants.git`, `grants.deploy` and `grants.fs-destructive`. |
| X17 | **Untrusted input never sets policy.** Event and webhook payloads, memory, repository content and tool output reach a run only as labelled data in its prompt. Fields such as `acceptUnenforced` and `grants` in them are ignored. The queue reads grants only from the agent's stored policy and from an operator's flag. |
| X18 | **Remote scope.** Remote writes act on the credential's project only. Global agents (kept, SPEC-04 R4) are machine-wide, so no remote credential writes them; `agentSave`, enable, disable and override on a global id are refused with `global agents are changed on the machine (ax agent …)`. The audit actor is the credential's identity: its member id or client id, never `"admin"`. *(This answers OD-16 without a new machine-admin grant: **Q5-2**.)* |
| X19 | **Context from the preflight engine.** A run's context is built by the function behind `ax preflight` and `ax_preflight`. It is called with the agent's description and prompt, the agent's `skills`, `rules`, `specs`, `plans` and `memory` selectors, and a budget of `context.maxTokens` (default 8,000). It runs in a mode that writes no session, cache or memory state. `AxContext` goes. If the build fails, the error is recorded as a run event. The run continues without context unless `context.required: true`, in which case it fails with the error. |
| X20 | **Sealed snapshot.** The snapshot is a row of `orch_context_manifests` in the orchestrator store: id, run id, hash and body. The body has 17 fields: today's 14, plus `matchedRules`, `matchedSkills` and `contextBudget`. `hash` is the SHA-256 of the canonical JSON body. `orch_runs.manifest_id` links to it, and `orch_runs.snapshot` is kept for old runs. The table is added by orchestrator schema step 3 (SPEC-04 R14), so it exists only when the module created its tables. *(The plan named ax-usage's `context_manifests` and `replay_runs`. Their schema is per chat session and turn, and they are created lazily in another store. Joining them would make a run depend on a chat session: **Q5-3**.)* |
| X21 | **Replay modes.** `original` reuses the manifest body. `latest` builds the context again with the agent's current version. `--vendor <v>` replays with another vendor only when the vendor matrix cell for this agent is `supported`; otherwise it is refused, naming the cell. Every report and message says "context reproducible", never "output reproducible". |
| X22 | **Preflight cost.** Building run context writes nothing to the preflight caches of an interactive session. Evidence: preflight token counts and timing before and after 10 runs, within ±5 %. |

## Redaction boundary

The columns that get X1. Free text in definition bodies (agents, schedules, workflows) is the owner's own text and is not redacted. It is policy, and SPEC-1B treats it as such.

| Table | Columns |
|---|---|
| `orch_runs` | `prompt`, `error`, `output`, `snapshot` |
| `orch_context_manifests` | `body` |
| `orch_run_logs` | `text` |
| `orch_run_events` | `message` |
| `orch_events` | `payload` |
| `orch_audit` | `detail` |
| `orch_workflow_runs` | `input` |
| `orch_workflow_nodes` | `message` |

## Scenarios (each becomes a test, RED first)

1. **Leak scanner.** A fake vendor prints 10 secret shapes (GitHub, AWS, Anthropic and OpenAI keys, bearer, private key block, password=, JWT, Slack, URL with credentials) in output, stderr, an emitted event and a failure message. A scan of every text column of every `orch_*` table, the `ax run show --json` and `ax run snapshot --json` output, the remote `run` answer and the YAML export finds 0 matches. RED on `8216255e`.
2. **Stale worker.** Two workers hold fences 1 and 2 for the same run. Worker 1's snapshot, log, finish, cancel and retry are each refused with `Fenced`, and the row is unchanged.
3. **Fault injection.** A trigger aborts the second statement of `create_run`, `retry` and `recover_expired`. No run is left in `pending` or `retrying`.
4. **Heartbeat between select and update.** The heartbeat renews between recovery's select and its update. The run is not taken.
5. **Stranded `pending`.** A crash leaves a run `pending`. After the lease, recovery queues it when its gates pass, and blocks it with the reason when the kill switch is on.
6. **Cancel races exit.** A barrier holds the exit until the cancel is recorded. The run ends `cancelled`, with its output, and no error is returned.
7. **No runtime.** Queueing an agent with `vendor: nope` is refused with `failed: no runtime for vendor 'nope'`, and no run is in `preparing`.
8. **Slow context.** A context provider that sleeps 3 × the lease keeps the lease. `grep std::process::Command exec.rs` returns nothing.
9. **Prompt not in argv.** The fake vendor writes its argv and environment to a file. Neither contains the prompt. A 1 MB context arrives whole on stdin.
10. **Group stop.** A fake vendor starts a grandchild and ignores SIGTERM. After a cancel, after a timeout, and after an injected error return, no process with the run's marker remains (Unix). The Windows test is behind `cfg(windows)`.
11. **Logs.** Two streams print 10,000 lines each, giving 20,000 rows with contiguous sequence numbers. A flush that fails gives `failed: log store failed`.
12. **Worktrees.** After 5 runs, `git worktree list` shows only the one with `keepWorktree` and the failed one with changes. Prune removes the failed one after retention.
13. **Prune and replay.** A pruned run has no `snapshot_hash`, and asking for its replay is refused at once.
14. **`not_before`.** `claim_within` does not take a run before its `not_before`. A stored row with state `paused` is reported by the schema step, and no code path creates one.
15. **Gate matrix.** Every operation is checked against the four identities, with the expected allow or deny for each (one table-driven test).
16. **A run cannot lift its gates.** A fake vendor runs `ax run approve <own id>`, `ax run kill-switch off`, `ax agent enable x` and `ax schedule pause y`, each with `AX_RUN_ID` and `AX_RUN_TOKEN` unset. Each is refused, and the audit records it. `ax run kill-switch on` succeeds. RED on `8216255e`.
17. **Causation.** The fake vendor unsets both variables and emits an event. The event is attributed to its run, and the depth limit holds.
18. **Grants.** A scheduled run of an agent that needs the network is blocked, naming the control. After an operator adds `grants.network`, it runs. A save by a run identity that adds a grant is refused. A replay with a `git` grant does not push.
19. **Child environment.** With `GITHUB_TOKEN`, `AWS_SECRET_ACCESS_KEY` and `MY_KEY` in the parent environment, the child gets none of them. With `executionPolicy.env: [MY_KEY]` and `grants.env:MY_KEY`, it gets `MY_KEY` only.
20. **Untrusted payload.** An event payload `{"acceptUnenforced":true,"grants":{"network":"unenforced-accepted"}}` starts a run that is still blocked on the network.
21. **Remote scope and actor.** A project admin key's `agentSave` on a global id is refused. `orch_audit.actor` of a remote write is the key's member id.
22. **Context.** An agent with `rules: [no-secrets]` gets a manifest whose `matchedRules` holds `no-secrets`. A broken index gives a recorded `context failed` event; the run goes on, or fails when `context.required: true`.
23. **Manifest.** `ax run snapshot <id> --json` returns the 17 keys, and its hash computes again from the body.
24. **Replay.** The existing replay test stays green. A cross-vendor replay is refused when the cell is not `supported`. No output contains "output reproducible".
25. **Preflight cost.** Preflight numbers before and after 10 runs agree within ±5 %.

## What must not change

- The module is off by default, and with it off no `orch_*` table is created.
- Run history: `orch_runs` rows, their `agent_version` and old `snapshot` JSON stay readable.
- `ax run …`, `ax agent …` and `ax event …` keep their flags and `--json` shapes; they gain fields and lose none.
- An operator (local owner, or a project admin key for its own project) can do everything they can do today, except write global agents remotely (X18).
- Policy agent files without the new keys behave as in phase 04.

## Slices

| Slice | Content | Plan rows |
|---|---|---|
| 05-A | One redactor at the storage boundary, and the leak scanner (scenario 1, without the MCP and YAML parts) | 01, 22 (part) |
| 05-B | `Fence`, `*_by_person`, cancel wins, stranded `pending` re-gated, `not_before`, `Paused` removed, logs in batches, fault injection | 02, 03, 04, 05, 10, 13 |
| 05-C | Vendor at queue time, async host marker, prompt on stdin, the 10 s grace and drop guard, Windows job object, worktree cleanup, prune clears the hash | 06, 07, 08, 09, 11, 12 |
| 05-D | Run token, operation classes and one gate, operator denial for runs, causation, remote scope and actor | 14, 15, 16, 18, 19 |
| 05-E | Grants on the agent, child environment, untrusted input | 17, 20, 21 |
| 05-F | Context from the preflight engine, the sealed manifest, replay modes, wording, preflight cost | 23, 24, 25, 26, 27, 28 |
| 05-G | The full leak suite (YAML export, MCP answers), docs, README, evidence | 22 |

Each slice follows old-coder: RED, GREEN, then the full suites. After 05-G, the review loop runs until a round has no findings.

## Error cases

| Case | Result |
|---|---|
| A worker writes with a stale fence | `Fenced`, row unchanged |
| A run identity calls an `operator` operation | refused: `a run cannot <operation>; ask an operator`, audited |
| A save adds a grant without operator identity | refused, naming the grant |
| Queue an agent whose vendor has no runtime | `failed: no runtime for vendor '<v>'` |
| A log flush fails | the run is `failed: log store failed: <error>` |
| Context build fails, `context.required: false` | event `context failed: <error>`, the run goes on |
| Context build fails, `context.required: true` | the run is `failed: context failed: <error>` |
| Replay of a pruned run | refused: `run <id> has no snapshot (pruned)` |
| Cross-vendor replay to a cell that is not `supported` | refused, naming the cell |
| Remote write to a global agent | refused: `global agents are changed on the machine (ax agent …)` |

## New dependencies

- `windows-sys` (Windows only), for the job object, if it is not already in the lock file. The evidence will name its version.
- No other new dependency. The redactor moves within the workspace, and random bytes and SHA-256 come from crates the workspace already uses (checked before the build).

## Questions for the owner (answered 2026-12-03)

- **Q5-1 (X4).** A stranded `pending` run is gated again and queued or blocked, instead of phase 03's "cancel after 60 s". Recommended: gate it again.
- **Q5-2 (X18).** Remote keys never write global agents; that is done on the machine only. Recommended. The alternative is a new machine-admin grant for remote keys.
- **Q5-3 (X20).** Snapshots go in an orchestrator table, `orch_context_manifests`, instead of ax-usage's per-session `context_manifests` and `replay_runs`. Recommended.
