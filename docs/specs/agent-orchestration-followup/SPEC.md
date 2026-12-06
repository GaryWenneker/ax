# Agent orchestration follow-up: deferred items

Spec id in ax: `agent-orchestration-followup`. Status: **draft, not approved.** Written on 2026-12-06 in phase 11 of the [agent orchestration overhaul](../agent-orchestration-overhaul/SPEC.md), as AOO-11-17 asks. Capturing this draft is not an approval of it, and nothing in it is started. It is taken up only after phase 12 closes, and only when the owner approves it.

Earlier requirements: [../agent-orchestration/SPEC.md](../agent-orchestration/SPEC.md) (`AO-*`). Where they were deferred: the overhaul spec, section *Earlier requirement ids mapped*; [PLAN-12](../agent-orchestration-overhaul/PLAN-12.md) scope; SPEC-10 C4 (node kinds); SPEC-09 Q9-3 (event sources); SPEC-11 Q11-6 (mid-run cost cap).

## What holds today

- The orchestration service runs on one machine per project: the holder of the project's service lease, inside `ax mcp remote serve` or `ax server run` (SPEC-03). A replication Replica never takes the lease; a role that cannot be read refuses (SPEC-03 S4). Two processes on one machine are tested; two machines sharing one project are not.
- Agent definitions are policy files (`.agents/agents/<id>.md`) and global agents in `~/.ax`. Schedules, workflows, runs, the ledger and the audit trail live in the project store `.ax/ax.db` (master N14, kept by phase 11's measurement; draft R1 of [SPEC-11-revision-note.md](../agent-orchestration-overhaul/SPEC-11-revision-note.md)). Replication protocol 3 does not carry any of them.
- Workflows have agent, approval and wait nodes. Conditions are guards on edges; triggers are schedule and event targets (SPEC-10 U2).
- One vendor has an adapter: Claude Code. Every one of its matrix cells is `not_verified`; no real run is recorded (AOO-06-04/05, AOO-12-03).
- Event sources: the eight types ax records and `custom.<name>` from `ax event emit`. No webhook, file-watch or push source.
- The per-run cost cap is checked after the run (`cost cap (post-hoc)`).

## Items

Each item names the earlier requirements, what is known, and the questions to answer before a detail spec. None has an estimate yet.

| # | Item | Earlier ids | Known now | Questions before a detail spec |
|---|---|---|---|---|
| F1 | Replication of definitions | AO-1-10 | Schedules, workflows, limits and runs are not replicated. Whether policy sharing already carries `.agents/agents` files was not checked for this draft. The earlier spec asks that received definitions arrive disabled and pending review. | Which datasets (agents, schedules, workflows, limits) and in which protocol version? Does a received agent need its own review state beside the policy review? What happens to grants, which only an operator may add? |
| F2 | Remote workers | AO-3-14, AO-4-05..07 | Runs execute only on the lease holder. Run tokens, process groups and the gate assume one machine. | How does a worker authenticate (node credentials of replication, or a new grant)? What does a worker report (OS, architecture, runtimes, capacity, isolation), and how is a claim fenced over HTTP? How is a run token checked on another machine? What does backpressure look like when no worker has capacity? |
| F3 | Primary-only scheduling across nodes | AO-3-15 (master D5) | On one machine a Replica never takes the lease (SPEC-03 S4). Across machines nothing prevents two Primaries of different stores from firing the same schedule, and there is no shared event dedup. | Is the Primary the only scheduler for a replicated project, with Replicas as workers only? How are two nodes given the same event kept to one run? What does a disconnected Replica do? |
| F4 | New workflow node types | AO-6-02, AO-6-03 (typed variables), AO-6-07 (workflow budget) | Agent, approval and wait nodes only; guards on edges; a workflow budget is a `workflow`-scope limit since phase 11 (AOO-11-05). | Which kinds first (condition as a node, subworkflow, notification, webhook, bounded loop)? How does each keep "no control flow reads agent prose" (SPEC-10 U3)? How does a loop stay bounded and resumable after a restart? |
| F5 | Further vendors | AO-2-04, AO-2-06 | The matrix lists vendors with `not_verified` cells; a vendor with no verified format has no adapter (phase 06). | Which vendor next, and from which documentation or recorded run as its source? Which of the twelve adapter operations can it support? |
| F6 | Event sources | AO-3-03 (webhook, file) | Deferred by SPEC-09 Q9-3. | Authentication and replay protection of a webhook; debounce of file events; which process watches files. |
| F7 | A mid-run cost cap | AOO-11-06 (first half) | Post-hoc for every runtime (SPEC-11 Q11-6). Claude Code runs use `--output-format json`, which has no stream. | Is a streamed cost available and verified for any runtime? What does a run stopped at its cap end as? |
| F8 | A local (stdio) MCP tool for orchestration | none (named as missing in the guide's *What is not there yet*) | Only the remote `ax_orchestration` behind the admin grant. | Which actions, and how does the gate tell the owner from a run on stdio? |

## What must not change

- With the module off, nothing reads or writes orchestration state (master N1).
- A Replica never schedules (master D5); a role that cannot be read refuses.
- Refusals are decided before a run is stored; budget checks stay in the transaction that stores or moves the run.
- No credential is stored or replicated (N12).
- No capability is claimed without a source; no platform is claimed without evidence (only Linux is tested today).
- `crates/ax-web` and `crates/ax-desktop-client` are not touched (`slim-ax-only`).

## Not in this draft

- The order of the items and any phase numbering: the owner decides after phase 12.
- Requirements, scenarios and tests: each item gets its own detail spec when it is taken up.
