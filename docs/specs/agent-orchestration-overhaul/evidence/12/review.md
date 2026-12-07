# Phase 12 independent review (AOO-12-01, SPEC-12 V1, Q12-5)

Slice 12-A. One read-only review with fresh context. Base: branch `ccr-1c3a22de-jkmzkj`, HEAD `31b28ede`.

How it was done:
- ax MCP was unreachable (the server binary could not be started), and the CLI preflight hung. Mode: DEGRADED. Every reference below was opened by hand.
- No source file was edited. Nothing was built, tested or committed.
- Line numbers are those of HEAD `31b28ede`. During the review another session changed `srv`, `cli`, `orch/runs.rs` and `orch/error.rs` in the working tree; the cited lines were checked against `git show HEAD:<path>`.
- Each finding was checked by reading the code. Items that could not be shown with a concrete scenario were dropped.
- Known items are not repeated as new findings: EVIDENCE-10 P1–P8 and EVIDENCE-11 P1–P6 (see [inventory.md](inventory.md)).

Path abbreviations:
- orch = `crates/ax-orchestrator/src`
- srv = `crates/ax-mcp/src/remote/orchestration.rs`
- cli = `crates/ax-cli/src/commands/orch.rs`
- ui = `crates/ax-admin/web-ui/src`

## Counts

| Class | Count |
|---|---|
| Real defect (to the fix batch) | 3 |
| Pink gate (paused) | 7 |

## Checklist verdicts

| # | Check | Verdict | Notes |
|---|---|---|---|
| 1 | Module off (N1) | **Fails** (RD-1) | Off with nothing stored: no table is created, MCP answers "nothing is stored" (srv:608-616), the CLI gate answers the same (cli:1149-1173), `health` reads nothing (srv:715-729), a run is refused `Disabled`. But a read of an older stored schema runs the schema steps while off. Reading stored data while off is allowed by AOO-02-04; SPEC-12 "nothing reads" is stricter in wording (PG-7). |
| 2 | Gate on every action | **Holds** (latent risk PG-1) | Of the 63 MCP actions, each of the 30 write actions has an explicit arm in `operation()` (srv:313-338) and `access()` (srv:275-301). The 33 read actions (`module` included) fall to `_ => Read`; none of them writes orchestration state except `limits` (PG-2). The CLI maps every command (cli:1190-1290); `run_operations` and `workflow_operations` are exhaustive. Local MCP `ax_policy_manage kind=agent` is gated (`crates/ax-mcp/src/tools.rs:3233-3245`). Remote `ax_orchestration` is admin only (`crates/ax-mcp/src/remote/server.rs:1228-1233`). |
| 3 | Write-first transactions | **Holds** in the orchestrator; gaps outside (PG-4) | Every orchestrator write transaction begins with `begin_write` (`BEGIN IMMEDIATE`, orch/schema.rs:450-460). The one deferred `pool.begin()` (orch/runs.rs:2360) only reads and is rolled back. |
| 4 | Redaction at the storage boundary | **Holds** for the named fields; gaps PG-3 | Prompt (runs.rs:2472), output, error and vendor session (runs.rs:2216-2221), run events (runs.rs:749), logs (runs.rs:3726), snapshot (runs.rs:2004-2031), audit detail (runs.rs:461, 483), event payload (events.rs:617), workflow input and node text (workflow.rs:1861-2126). `/health` names no project, path or error (tested, EVIDENCE-11:45). |
| 5 | Unknown cost and failed requests | Cost **holds**; failed read **fails** (RD-3) | CLI prints "cost unknown" / "unknown" (cli:2403-2406, 2447-2450). `runs::cost_text` (runs.rs:960-969) and the UI `cost` / `knownCost` never print $0.00 for unknown cost. |
| 6 | Replica never executes runs | **Fails** (RD-2) | The service (orch/service.rs:586-605) and `run_once` (service.rs:1052-1065) refuse a Replica. The CLI foreground run does not. |
| 7 | Budget check in the insert transaction | **Holds** | `create_run_checked` inserts, throttles and runs `gates()` with `budget_verdict` inside one `begin_write` transaction (runs.rs:2455-2592). Refusals before the insert (module, kill switch, runtime, disabled agent) store nothing. |
| 8 | Anything else | See RD-1 to RD-3 and PG-5, PG-6 | |

## Real defects

### RD-1. A read while the module is off runs the schema steps and creates tables

- **Where:** orch/schedule.rs:966-967 (`schedule::list` calls `ensure_schema`); orch/service.rs:156-160 (`lease_holder` calls `ensure_schema` once `has_tables` is true); orch/schema.rs:486-509 (`ensure_schema` runs `check`, which opens `BEGIN IMMEDIATE`, creates tables and records steps). About 79 call sites use `ensure_schema`, many of them reads. The gates let a read through when tables exist: cli:1149-1173 and srv:608-616.
- **Scenario:** A project used orchestration under 2026.3.0, so `.ax/ax.db` holds `orch_runs` at an older schema. After the upgrade the module stays off (the upgrade test says so). The owner runs `ax schedule list`, `ax worker list`, or opens the admin Overview (MCP `overview`). The read reaches `ensure_schema`. While the module is off, it creates `orch_schema_version`, records every step, adds the newer tables and columns, and (step 3) rewrites `paused` runs to `interrupted` with new run events.
- **Why it is a defect:** wrong state and an unmet requirement. Master spec "Must not: create any table on a read"; N2 "no `orch_*` table is created" while off; AOO-02-04 "only on stored data, without creating tables"; SPEC-04 R14 "tables are created only when the module first needs them". The upgrade test only checks `health::read` and `create_run` while off, so it does not catch this.
- **Test that fails before a fix:** in `crates/ax-mcp/tests/upgrade_2026_3_0.rs`, step 1 (module off), call `schedule::list(&pool)` and `service::lease_holder(&pool)` (or MCP `remote_tool` with `overview`), then assert `orch_tables(&pool)` equals `tables_before` and `orch_schema_version` does not exist. Today both asserts fail.

### RD-2. `ax agent run` and `ax run replay` execute a run on a Replica

- **Where:** cli:1398-1419 (`run_to_end`: `claim_within`, then `exec::execute`, with no replication role check). Callers: cli:1938-1941 (`ax agent run` without `--no-wait`) and cli:2674-2677 (`ax run replay` without `--no-wait`). Compare orch/service.rs:1052-1065, where `run_once` refuses a Replica and a role that cannot be read.
- **Scenario:** On a machine whose `~/.ax/global.db` has `local_replication_status.role = 'replica'`, with the module on, the owner runs `ax agent run reviewer`. `create_run` queues the run, `run_to_end` claims it and starts the vendor runtime on the Replica. Expected: refused with "this node is a Replica: the Primary schedules and executes", as `ax schedule serve --once` refuses.
- **Why it is a defect:** an unmet requirement. N4 "the Replica check fails closed"; SPEC-03 S4 Primary-only; SPEC-12 "a Replica never executes runs".
- **Test that fails before a fix:** a CLI process test with a scratch home whose global store marks the node `replica`, the module on, a fake `claude` runtime that writes a marker file, and a policy agent. Run `ax agent run <agent>`. Assert a non-zero exit with the Replica message, no marker file, and the run not in `preparing`, `running` or `completed`. Add the same case for `ax run replay`, and one with an unreadable `local_replication_status` (fail closed). Today the run completes.

### RD-3. The agent's Definition tab shows "No text." when its read fails

- **Where:** ui/pages/agents.tsx:464-466 (`body` is `''` when `one.result.isError` or `one.error`) and ui/pages/agents.tsx:512 (renders `<p className="hint">No text.</p>`). The branch for a key without the admin grant (agents.tsx:513) shows an empty `<pre>` the same way.
- **Scenario:** The admin opens an agent under Policy > Agents. The `ax_agents {name}` read fails: the server answers `isError` (store locked, agent file unreadable) or the network drops. The Definition tab says "No text." as if the agent had an empty prompt. The error text is not shown.
- **Why it is a defect:** a failed request shown as empty. N15: "An error is never shown as an empty state." The rest of these pages uses `QueryView` or keeps the last good read.
- **Test that fails before a fix:** a browser story in `crates/ax-admin/web-ui/e2e/orchestration-views.spec.ts` that answers the `ax_agents` call with `name` by an `isError` result ("agent store locked"). Open the agent. Assert the tab shows the error text and does not show "No text.". Today it shows "No text.".

## Pink gate (paused)

Below the bar: no wrong output or state was shown for these, or they are latent.

| # | Finding | Where | Why below the bar |
|---|---|---|---|
| PG-1 | The MCP maps end in `_ => Operation::Read` and `_ => Access::Read`. A new write action without an arm would be gated as a read. | srv:301, 337 | Latent. Every current write action has an arm. Slice 12-B (V9) removes the default. |
| PG-2 | MCP `limits`, gated as a read, migrates the limits of before 11-B into `ax.json` and `config.json` while the module is on. | srv:1478-1486 | A one-time move of the owner's own settings, described in SPEC-11 R8. Remote `ax_orchestration` is admin only. |
| PG-3 | Some stored text is not passed through `redact`: a schedule's last fire reason (from `error.to_string()`), event outcome reasons, and the service lease `health` JSON. | orch/schedule.rs:1305-1324, 1475; orch/events.rs:1741-1753; orch/service.rs:215-235 | N12 says every stored text. No path was found where these carry a secret: they are texts ax writes itself. |
| PG-4 | Deferred transactions that read before their first write, outside the orchestrator. | `crates/ax-usage/src/spec_hierarchy.rs:507-509` (`write_approval`), `:946-956`; `crates/ax-mcp/src/remote/oauth.rs:164-166` (`remove_inactive`) | Same class as EVIDENCE-11 P5. A busy failure is returned as an error, not lost. |
| PG-5 | An `ax.json` that exists but cannot be read (permissions, I/O) is read as no file. A project's `orchestration.enabled: false` is then ignored when the machine is on. | orch/settings.rs:226-231 | Needs an unreadable project file; a file that does not parse fails closed. |
| PG-6 | The kill switch is read before the insert transaction. A run created while the switch is being turned on stays `queued` and is not among the runs the switch cancelled. | orch/runs.rs:2401-2403 | Claims check the switch (runs.rs:3040, 3106), so it does not start while the switch is on. It may run after the switch is turned off. |
| PG-7 | SPEC-12 "With the module off, nothing reads or writes orchestration state" is stricter than approved AOO-02-04, which lets reading and stopping work on stored data while off. | SPEC-12.md "What must not change"; PLAN-02:21 | Wording; FINAL-REPORT should name AOO-02-04 as the rule. |

## Where each item goes

| Item | Goes to |
|---|---|
| RD-1, RD-2, RD-3 | The after-phase fix batch (slice 12-I), each red first with the test named above. |
| PG-1 | Slice 12-B, which already plans the explicit map. |
| PG-2 to PG-7 | Pink gate, listed in FINAL-REPORT for the owner. |
