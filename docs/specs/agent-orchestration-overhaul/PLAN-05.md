# PLAN-05: execution, context and security

Spec: [SPEC.md](SPEC.md) (N7–N12) · Previous: [PLAN-04](PLAN-04.md) · Next: [PLAN-06](PLAN-06.md)

Plan id in ax: `aoo-plan-05`. Depends on: PLAN-04.

Numbering: the owner's phase 05, "Execution, Context and Security". It joins the former PLAN-04 (execution engine), PLAN-06 (security) and PLAN-08 (context).

> Phase 03 already delivered parts of the former PLAN-04 rows: retry in one transaction, atomic recovery, recovery of `pending` and `retrying` runs, the heartbeat from claim to finish, async git, and process-group stopping with a grace period (see [EVIDENCE-03](EVIDENCE-03.md)). Those boxes are ticked here only when phase 05 checks them against these acceptance criteria.

## Requirements

### Execution engine (former PLAN-04)

- [ ] **AOO-05-01** Every stored text passes ax-usage `redact` at the repository boundary: log, output, error, snapshot, event payload, audit detail. `crates/ax-orchestrator/src/redact.rs` is removed.
  - *Acceptance:* a leak test runs a fake vendor that prints 10 secret shapes. Every column of every `orch_*` table is scanned, giving 0 matches. This is RED on `7938f5bc` via `orch_runs.output` (S8).
- [ ] **AOO-05-02** Every worker write takes a `Fence`, and a lower token is refused. Human writes are the `*_by_person` functions.
  - *Acceptance:* a test with two workers and a stale token tries snapshot, log, finish, cancel and retry. Each write by the stale worker is refused, and the row is unchanged.
- [ ] **AOO-05-03** `retry`, `create_run` (insert plus transition) and `recover_expired` are each a single transaction. `recover_expired` re-checks the lease in its UPDATE.
  - *Acceptance:* fault-injection tests abort between statements and find no run in `retrying` or `pending` afterwards.
  - *Acceptance:* a heartbeat that renews between select and update is not fenced out.
- [ ] **AOO-05-04** `pending` and `retrying` are covered by recovery.
  - *Acceptance:* a run left in either state by a crash is moved to `queued` (if never claimed) or `interrupted` within one recovery pass.
- [ ] **AOO-05-05** Cancel racing a normal exit ends as `cancelled` when the cancel was recorded first, keeping the output. It never errors.
  - *Acceptance:* a deterministic test with a barrier between cancel and exit gives a terminal state, no Err, and output stored.
- [ ] **AOO-05-06** The runtime and vendor are resolved before claim. A missing or unknown vendor rejects at queue time with `failed: no runtime for vendor '<v>'`.
  - *Acceptance:* S6 shows no run in `preparing`, and the error text has no double space.
- [ ] **AOO-05-07** The heartbeat runs from claim to finish, including `preparing`. Git and process calls are async (`tokio::process`). No synchronous `std::process` call remains in `exec.rs`.
  - *Acceptance:* a context provider that sleeps 3 × lease does not lose the lease.
  - *Acceptance:* `grep -n "std::process::Command" crates/ax-orchestrator/src/exec.rs` returns nothing.
- [ ] **AOO-05-08** Prompt and context go to the vendor through stdin or a 0600 temp file, never argv.
  - *Acceptance:* the fake vendor asserts that argv contains no prompt text, and a 1 MB context succeeds.
- [ ] **AOO-05-09** Process lifecycle:
  - Unix: SIGTERM, a grace period (default 10 s), then SIGKILL to the group.
  - Windows: a job object with kill-on-close.
  - All exit paths, including errors, kill the group.
  - *Acceptance:* a fake vendor that spawns a grandchild and ignores SIGTERM: after cancel, the timeout and an error return, no process with the run's marker env var remains (Unix test; Windows test behind `cfg(windows)` in CI).
- [ ] **AOO-05-10** Log lines are buffered per run with an in-memory sequence and flushed in batches. A flush error fails the run with `log store failed` instead of being dropped.
  - *Acceptance:* two streams printing 10,000 lines each store 20,000 rows with contiguous sequences.
- [ ] **AOO-05-11** Worktrees are removed (`git worktree remove --force` plus prune) when the run ends, unless `keepWorktree` is set or the run failed with changes. Prune removes the rest.
  - *Acceptance:* after 5 runs, `git worktree list` shows only kept ones.
- [ ] **AOO-05-12** Prune clears `snapshot_hash` together with `snapshot`. Replay of a pruned run is refused at request time.
  - *Acceptance:* test. AO-11-03: retention reads the existing retention setting.
- [ ] **AOO-05-13** `claim()` honours `not_before`. The `Paused` state is either reachable (pause and resume a run) or removed from the enum and the concurrency count.
  - *Acceptance:* tests for both.

## Old and new behaviour

| Action | Before | After |
|---|---|---|
| Secret printed by an agent | stored in `output` | `[redacted]` |
| Agent with no vendor | stuck in `preparing` | refused at queue time |
| Prompt | in argv | stdin |

### Security (former PLAN-06)

- [ ] **AOO-05-14** Every run process gets a run capability token. It is stored hashed and expires at run end. The `gate` classifies operations as `read`, `author`, `operator` or `run-self` (a run reporting its own events).
  - *Acceptance:* the gate matrix test runs every `Operation` against the identities local owner, project admin key, client key and run token, and checks the expected allow or deny for each.
- [ ] **AOO-05-15** A process with a run token, or with `AX_RUN_ID` set, is denied every `operator` operation:
  - approve
  - kill switch
  - budget set or clear
  - enable or disable
  - grant
  - schedule change
  - accept-unenforced

  - *Acceptance:* a fake vendor that runs `ax run approve <its own id>` and `ax run kill-switch off` gets a refusal, and the audit records the attempt. This is RED on `7938f5bc`.
- [ ] **AOO-05-16** Event causation comes from the run token, not from the environment.
  - *Acceptance:* a fake vendor that unsets `AX_RUN_ID` and emits an event is still attributed to its run, so the depth and self-trigger limits hold.
- [ ] **AOO-05-17** Grants replace the CLI-only bypass:
  - `grants.<control> = unenforced-accepted` is stored as policy on the agent;
  - it is set only by an `operator` identity;
  - it is audited;
  - it applies to every trigger kind.

  `--accept-unenforced` stays, as a one-run grant for manual runs by an operator.
  - *Acceptance:* a scheduled run of an agent with a network grant runs. Without the grant it is blocked, naming the control (S6b stays the same).
  - *Acceptance:* a replay can never use a git or deploy grant.
- [ ] **AOO-05-18** Remote MCP writes are scoped to the credential's project. Global definitions, if Q2 keeps them, need a machine-admin grant.
  - *Acceptance:* a project-admin key calling `agentSave` on a global id is refused (test for OD-16).
- [ ] **AOO-05-19** The audit actor is the credential identity (member or client id), never the literal `"admin"`.
  - *Acceptance:* remote_admin test asserts that `orch_audit.actor` equals the key's member id.
- [ ] **AOO-05-20** Deploy, push and destructive filesystem work need an explicit grant (old AO-8-04). The environment allowlist removes credential variables unless the agent references them by store name.
  - *Acceptance:* a test checks the child environment: no `*_TOKEN`, `*_KEY` or `AWS_*` unless the agent references them by name.
- [ ] **AOO-05-21** Untrusted inputs cannot change enforced policy:
  - webhook payload
  - event payload
  - memory
  - repository content
  - tool output

  - *Acceptance:* a payload containing `{"acceptUnenforced":true,"grants":{...}}` is ignored, as the test shows.
- [ ] **AOO-05-22** Secret-leak suite over exports, snapshots, logs, outputs, events and audit (old AO-8-09).
  - *Acceptance:* part of the AOO-05-01 scanner, extended to YAML export and the MCP responses.

### Context, snapshot, replay (former PLAN-08)

- [ ] **AOO-05-23** A run's context comes from the shared preflight engine (the same function as `ax preflight` and `ax_preflight`). Its inputs are the agent's skills, rules, specs, plans and memory selectors, with a token budget (`context.maxTokens`, default 8,000).
  - *Acceptance:* `AxContext` in `ax-cli` is removed.
  - *Acceptance:* a test asserts that the snapshot lists the matched rule ids for an agent that names a rule.
- [ ] **AOO-05-24** A context build failure is recorded, not swallowed. The run continues without context only if `context.required` is false; otherwise it fails with the error.
  - *Acceptance:* both paths are tested.
- [ ] **AOO-05-25** The snapshot is a sealed `context_manifests` row with a content hash, linked from `orch_runs.manifest_id`, and holds the 17 fields of the original request.
  - *Acceptance:* `ax run snapshot <id> --json` returns the 17 keys, and the hash re-computes.
- [ ] **AOO-05-26** Replay uses `replay_runs` in three modes: `original` context, `latest` context, and another vendor that the matrix marks compatible. Replay never has push, deploy or network grants unless a person grants them for that replay.
  - *Acceptance:* the existing replay test stays green, and a cross-vendor replay is refused when the matrix cell is not `supported`.
- [ ] **AOO-05-27** Reports say "context reproducible", never "output reproducible".
  - *Acceptance:* text check in the CLI and MCP output.
- [ ] **AOO-05-28** Preflight cost is unchanged: building a run's context does not write to the preflight caches of the interactive session.
  - *Acceptance:* preflight baseline before and after 10 runs (same numbers ±5%).
