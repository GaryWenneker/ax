# SPEC-10: visual workflow designer

Master spec: [SPEC.md](SPEC.md) · Plan: [PLAN-10.md](PLAN-10.md) · Previous: [SPEC-09.md](SPEC-09.md)

Status: **approved by the owner on 2026-12-05**, with the recommended answer to every question: Q10-1 "Correct, move to 12", Q10-2 "Guards + targets", Q10-3 "Output schema", Q10-4 and Q10-5 "Blocked + retries", Q10-6 "Workflow template", Q10-7 "Agent limits only", Q10-8 "No new dependency" and Q10-9 "Layout block". U1-U8 stand as written. Scope: the owner's instruction "Continue" after phase 09 (2026-12-05), which follows PLAN-10. Everything is built in the headless ax and the headless admin; `crates/ax-web` and `crates/ax-desktop-client` are not touched.

## Audit (base `07348dad`)

Paths: orch = `crates/ax-orchestrator/src`, srv = `crates/ax-mcp/src/remote/orchestration.rs`, cli = `crates/ax-cli/src/commands/orch.rs`, UI = `crates/ax-admin/web-ui/src`, guide = `site/src/content/docs/guides/agent-orchestration.md`.

What already holds:
- Workflows are stored as canonical JSON with a version and a revision row per change; `create` and `basedOn` hold on save on every interface; delete is refused while a run is active; an agent referenced by a workflow cannot be deleted (orch/workflow.rs:154-290, orch/store.rs:521-540).
- A run keeps its own copy of the definition (workflow.rs:407-443).
- Validation covers ids, 1-200 nodes, unique ids, `needs` and `when` references, and cycles (workflow.rs:67-138); save checks that agents exist.
- Three node kinds exist and execute: `agent`, `approval`, `wait` (workflow.rs:15-29). Nodes run in parallel when their needs are met; a failed need skips its dependants; `when` reads a recorded outcome, never agent prose (workflow.rs:528-566).
- Agent nodes go through `runs::create_run` (module, kill switch, budget, approval, grants, queue), with key `workflow:{id}:{node}` and the workflow run as correlation (workflow.rs:582-612).
- The service advances workflows every tick and when a run ends (orch/service.rs:277, 400, 785-789).
- MCP has 9 workflow actions; the CLI has `ax workflow list|create|delete|validate|run|status|approve|cancel|history` and reads JSON or YAML.
- The admin has a Workflows page (table, Delete, Start, runs with node states, Approve, Cancel) and an editor with a JSON textarea and a read-only SVG column graph (UI/pages/orchestrationEditors.tsx:495-576, UI/orchestrationModel.ts:653-688).
- Pan and zoom code and tested `zoomAt`/`fitView` exist (UI/pages/architecture.tsx:311-360, UI/forceLayout.ts); `yaml` 2.8.1 is already a dependency.
- The e2e seed runs `e2e-release` (agent, then approval) with the stand-in `claude`.
- The Website Maintainer *agent* template and its reference schedule exist (orch/templates.rs:11-16, 156-175).

| # | Gap | Where | Rows |
|---|---|---|---|
| G1 | No graph editing: a JSON textarea and a static picture. No drag and drop, zoom, pan, connect, select, configuration panel or dependency view; `when` edges are not drawn. The guide says "not there yet". | UI/pages/orchestrationEditors.tsx:533-556; guide:573 | 01 |
| G2 | The layout is a column by longest path and a row by insertion order: no crossing reduction, edge routing, label sizes or stored positions. | UI/orchestrationModel.ts:653-688 | 01 |
| G3 | No condition or trigger: schedules and events target only agents, so a workflow starts only by hand. The `iteration` column is unused. | workflow.rs:15-29; orch/schedule.rs:144-148; orch/schema.rs:227 | 02, 06 |
| G4 | `wait` has no test; `secs` is an unbounded `u64` and `secs as i64 * 1000` can overflow. Approval has no reject and no timeout. | workflow.rs:28, 572-582, 666-691 | 02, 04 |
| G5 | Data flow is one `{{input}}` substitution: no declared inputs, step outputs, output schema or mappings. `{{input}}` is pasted unfenced, from the redacted stored input. | workflow.rs:428, 473, 586 | 03 |
| G6 | A node cannot set vendor, model, timeout, retries or cost limit, although `NewRun.vendor` exists. | workflow.rs:41-53, 582-597 | 02, 03 |
| G7 | Validation lacks connectivity, required configuration (empty prompt, wait bounds), agent enabled and runtime ready, grants, permissions and budgets. Unknown keys are dropped silently (OD-38). `workflowValidate` does not check agents while save does. One error string, not a list per node. | workflow.rs:41-63, 67-138, 160-164; srv:1197-1203 | 04 |
| G8 | Only the CLI reads YAML; the admin parses JSON only; storage is canonical JSON (comments and key order are lost). | UI/orchestrationModel.ts:322-330 | 04 |
| G9 | Node states lack `queued`, approval-required for an agent run that waits for run approval (it reads `running`), and `blocked`: a refusal (budget, no runtime, disabled agent) fails the node. States are shown as a list, not on the graph. | workflow.rs:310-320, 495-515, 605-614; UI/pages/orchestration.tsx:476-487 | 05 |
| G10 | No retry at node or workflow level; `runRetry` on a failed node's run does not reopen the node or the workflow run. | workflow.rs:494-515, 624-639 | 05 |
| G11 | A cancelled agent run marks its node `cancelled` and the workflow ends **`completed`**. | workflow.rs:500, 624-630 | 05 |
| G12 | Restart: a node whose run was mid-run becomes `failed` (via `unknown_outcome`/`interrupted`) and the workflow fails; nothing resumes. No test stops the service mid-workflow. The guide's restart claim (guide:346) is overstated. | runs.rs:1642-1674; tests/workflows.rs:141 | 07 |
| G13 | Engine robustness: `advance_all` stops at the first failing run; a missing node row panics; `advance` is neither fenced nor transactional (a cancel during it can leave a run started in a cancelled workflow); the executor's auto-retry stores `failed` before requeueing, so a tick in between fails the node. | workflow.rs:493-661, 694-718; exec.rs:1323-1337 | 05, 07 |
| G14 | Workflow revisions are written but never read: no history, diff or restore. | workflow.rs:217-227 | 04 |
| G15 | CLI `workflow status` calls `advance` (which can start runs) under `Read` access; MCP takes the input as `prompt`, the CLI as `--input`; no definition read on the CLI and no revisions read anywhere. | cli:1009-1019, 1090-1099, 2538-2545; srv:1291-1296 | all |
| G16 | No Website Maintainer reference *workflow* exists. The stand-in `claude` always answers `{"result":"e2e done"}`, so it cannot give per-node structured outputs or a "no change" branch. | templates.rs; tools/ax-admin-e2e.sh:60-67 | 06 |
| G17 | No browser story covers graph editing, layout, or live states on the graph with cancel, approve and retry. | e2e/*.spec.ts | 01, 05 |
| G18 | The guide and references describe only three kinds, `{{input}}` and the overstated restart claim. | guide:315-348, 573; reference/cli.md:2286-2298; reference/mcp-server.md:93 | all |

## Conflicts with approved decisions

| # | PLAN-10 / audit says | Approved before | Proposed |
|---|---|---|---|
| C1 | PLAN-10 is the visual workflow designer. | SPEC.md:101 maps AOO-10 to "Interfaces: CLI, MCP, service-crate consolidation"; SPEC.md:209 maps AO-9-* to AOO-10; SPEC.md:191 maps AO-1-01..09 "plus AOO-10 for the CLI"; SPEC.md:102 names PLAN-11 "Admin UI". | Correct the mappings in this phase, as SPEC-08 C7 and SPEC-09 C1 did: AO-6-* maps to AOO-10; AO-9-03 and AO-9-05 move to AOO-12. **Q10-1** |
| C2 | — | SPEC.md:202 maps AO-6-* to "AOO-05-10 … and AOO-04" (log buffering and the registry). | Same correction. **Q10-1** |
| C3 | — | AOO-02-15 (a compile-time `orchestration` feature, N2) was moved to "PLAN-10 (interfaces)"; PLAN-10 does not list it and it is not built. | Reassign it to PLAN-12. **Q10-1** |
| C4 | 10-02 allows condition and trigger nodes once the backend executes them. | SPEC.md:202: new node types are deferred; AOO-11-17 lists them as follow-up work. | No new node kinds: a guard on an edge and a workflow as a schedule or event target (U2). **Q10-2** |
| C5 | 10-05 needs a `blocked` state. | SPEC-05 X5 and SPEC-09: no `blocked` run state. | `blocked` is a *node* state with a reason, never a run state (U5). **Q10-4** |
| C6 | 10-04 validates budgets and permissions. | AOO-11-05 puts budget scopes (workflow scope included) in phase 11; grants are per agent and set by an operator (N9, X15). | Phase 10 checks against the existing agent grants and limits only (U4). **Q10-7** |
| C7 | 10-06 asks for a Website Maintainer workflow. | Old AO-12-02 defines Website Maintainer as an agent plus schedule plus triggers; AO-6-10's spec-updated workflow needs a bounded loop, which is deferred; SPEC-09 Q9-3 deferred push sources. | A reference workflow template without a loop, started by its schedule and `spec.updated` (U7). **Q10-6** |
| C8 | Guide:346: the service "continues a workflow after a restart". | — | Wrong for nodes that were mid-run; fixed with U6 and the guide. |

## Decisions (proposed)

| # | Decision |
|---|---|
| U1 | **Designer (10-01).** The workflow editor becomes a graph canvas in SVG with pointer events, built on the existing `zoomAt`/`fitView` and the architecture page's pan and zoom; **no new dependency** (Q10-8). Add a node from a palette (agent, approval, wait), drag to move, drag from a node's port to another to connect (`needs`), select a node or edge, Delete removes it, a configuration panel edits the selected node, and a dependency view highlights a node's ancestors and dependants. Automatic layout is a pure layered model (longest-path layers, barycenter ordering to reduce crossings, label-width node sizes, orthogonal edge routes) with tests. Positions are stored in an optional top-level `layout: {nodeId: {x, y}}` that the engine ignores and that is versioned with the workflow (Q10-9). Keyboard: every action has a key and a focusable control; the canvas has a list view equivalent for screen readers. |
| U2 | **Node semantics (10-02).** Only `agent`, `approval` and `wait` exist as kinds (C4). A **guard** extends `when`: `{node, outcome?, field?, op?, value?}` reads a recorded outcome or a schema-validated output field of a needed node (`op`: eq, ne, lt, le, gt, ge, in, exists). Guards never read prose. A workflow becomes a target of schedules and events (`target: {workflow: id}` beside `agent`), through the SPEC-09 fire path, its safeguards and `lastFire`; the designer shows guarded edges and trigger badges. `wait.secs` is bounded 1..604800. `approval` gains `reject` (the node ends `failed` with the reason) and an optional `timeoutSecs` (then `failed`, reason "approval timed out"). An agent node may set `vendor`, `model`, `timeoutSecs`, `retries` (0..5) and `maxCostUsd`, each checked against the agent's own limits (it may narrow, never widen). |
| U3 | **Data flow (10-03).** A workflow declares `inputs: {name: {type, required, default}}` (string, number, boolean, enum), checked at start. An agent node may declare `output: {schema}` (a JSON Schema subset: object, properties, required, type, enum, minimum, maximum, maxLength; at most 32 properties, 8 KiB). The run's normalized result must parse as JSON and validate **before redaction**; a mismatch fails the node with "output does not match its schema: <path>". Only the validated object is stored, redacted at the storage boundary; a guard reads the stored value, so a redacted field reads as redacted (Q10-3). Mappings `{{inputs.name}}` and `{{nodes.<id>.output.<field>}}` place values into a later prompt inside a fence it cannot close (SPEC-09 U6), each at most 8 KiB. A mapping to a node that is not an ancestor is refused at validation. Parallel paths are nodes without a need between them; a join is a node with several needs. |
| U4 | **Validation (10-04).** One validator, used by save, `workflowValidate` (MCP and CLI) and the admin, returns a list `[{node?, edge?, field, message}]`, all problems at once. It checks references, required configuration, connectivity (every node reachable from a start node), cycles, mapping and guard references (ancestors only, existing output fields), wait and retry bounds, and for each agent node: the agent exists, is enabled and approved, its runtime is ready, the grants its tools need are present, and node limits do not widen the agent's (Q10-7). Unknown keys are refused with their path on save (closes OD-38); stored workflows with unknown keys still load and say so. The admin shows each problem on its node or edge and in a list. JSON and YAML: the admin offers both views of the canonical form, parses either, and states that comments and key order are not kept (Q10-9). |
| U5 | **Live execution (10-05).** Node states: `pending`, `queued` (its run is queued or pending), `running`, `approval-required` (an approval node, or an agent run waiting for run approval), `blocked {reason}` (a retryable refusal: budget period used up, no runtime, kill switch; tried again each tick, ended by a person's retry or cancel), `completed`, `failed`, `skipped`, `cancelled`. Hard refusals (disabled or missing agent) are `failed` with the reason (Q10-4). A cancelled node makes the workflow `cancelled`, not `completed` (G11). The canvas colours each node by state with a text label (not colour alone), refreshes while the run is live, and offers Cancel (workflow), Approve and Reject (approval node or waiting run), and Retry (failed or blocked node). |
| U6 | **Retry and restart (10-05, 10-07).** `workflowRetry {id, node}` makes a new attempt of a failed, blocked or cancelled node (idempotency key `workflow:{id}:{node}:{attempt}`), reopens the workflow run and its skipped dependants, and is audited. A node with `retries` left retries itself after `failed`, `timed_out`, `unknown_outcome` or `interrupted`; without, it fails. `advance` runs under a per-workflow-run lease with a fencing token, inside one transaction per step, so two advancers (tick, MCP approve, CLI) and a cancel cannot start a run in a cancelled workflow; `advance_all` handles every run even when one fails; a missing node row is an error, not a panic; a run that is failed-then-requeued by the executor is read as still running (Q10-5). The CLI `workflow status` stops advancing (G15). |
| U7 | **Website Maintainer reference (10-06).** A workflow template `website-maintainer` (Q10-6): `inspect` (agent, output `{needsUpdate: boolean, summary: string}`) → guard `needsUpdate = true` → `update` (agent, output `{changed: boolean, files: string[]}`) → `validate` (agent, output `{passed: boolean, report: string}`) → guard `passed = true` → `approve` (approval) → `deploy` (agent with the deploy grant, which runs a stand-in deploy command in tests and never a real deployment). The "no update needed" path ends `completed` with nothing changed. It is started by its reference schedule and by `spec.updated`. The e2e stand-in `claude` answers per node from a marker in the prompt, so the run goes end to end with controlled runtimes; the evidence is a recorded run (node states, outputs, audit) in `evidence/10`. |
| U8 | **Interfaces and parity.** MCP and CLI gain `workflowShow`/`ax workflow show`, `workflowHistory` and `workflowRestore` (revisions, as agents have), `workflowRetry`/`ax workflow retry`, `workflowReject`/`ax workflow reject`, and `workflowTemplates`/`workflowTemplateInstall`. The input is `input` on both. Each is in the generated contract and the operation-enumeration test, with its gate. |

## Scenarios (each becomes a test, RED first)

1. Designer: add three nodes from the palette, connect them, move one, auto-layout, select and delete an edge, edit a node in the panel, save; reopen shows the same graph and positions (browser story; layout model tests for layering, crossing count and determinism).
2. Engine per kind: an agent node runs through `create_run`; an approval node waits and is approved or rejected; a wait node waits its seconds (tests per kind, with a fake clock).
3. Data flow: inputs are checked at start; a structured output validates and is stored; a mismatch fails the node with the path; a mapping fills a later prompt inside a fence; a guard on an output field takes one branch and skips the other; two parallel nodes join.
4. Validation: an isolated node, a missing agent, a disabled agent, a node that widens its agent's limits, a mapping to a non-ancestor, an unknown key, and a wait of 0 are each reported on their node, all in one answer; YAML and JSON give the same canonical form.
5. Live states: queued, running, approval-required, blocked (budget), completed, failed, skipped and cancelled are each shown on the canvas with a text label; Cancel, Approve, Reject and Retry work from the canvas (browser story with the stand-in runtime).
6. A cancelled node ends the workflow `cancelled`.
7. Retry: a failed node retried by a person runs a new attempt and its skipped dependants run; a node with `retries: 1` retries itself once.
8. Races: two advancers and a cancel at the same time start no run in a cancelled workflow and no duplicate run (two pools, as SPEC-09 scenario 12).
9. Restart: with the Supervisor running mid-workflow (one node running, one waiting for approval), stopping and starting the service resumes the workflow: the running node retries if it has retries, else fails with "interrupted by a restart"; the approval still waits; nothing runs twice (integration test).
10. Website Maintainer: installed from the template, started by a `spec.updated` event, runs inspect → update → validate → approve → deploy with the stand-in runtime and a stand-in deploy; with `needsUpdate: false` it ends `completed` after inspect.
11. A workflow as a schedule target fires through the SPEC-09 path and records `lastFire`.

## What must not change

- New workflows and schedules are stored paused or disabled where they are today; a workflow run is started only by a person, a schedule or an event.
- Every agent node goes through `create_run`; refusals are decided before a run is stored (SPEC-05 X5); no `blocked` *run* state.
- Grants are set by an operator on the agent (N9, X15); a workflow or a node never grants anything.
- Outputs and payloads are redacted before storage (N12); control flow never reads prose.
- Stored workflows and running workflow runs keep working; reads stay lenient.
- No paid runtime in any test; no external deployment.
- `crates/ax-web` and `crates/ax-desktop-client` are not touched.

## Slices

| Slice | Content | Rows |
|---|---|---|
| 10-A | Engine safety first: per-run lease and fencing, transactional advance, `advance_all`, no panic, the cancelled outcome, executor retry read, CLI status read-only. Race tests. | 05, 07 |
| 10-B | Engine model: inputs, structured outputs, mappings with fences, guards, node options, approval reject and timeout, wait bounds, retry and attempts, blocked, workflow as a schedule and event target. Schema step 12. Tests per kind. | 02, 03, 05 |
| 10-C | Validator and interfaces: one validator with a list of problems, unknown keys, revisions history and restore, retry, reject, templates; MCP and CLI parity; contract. | 04, all |
| 10-D | Designer: canvas, palette, connect, move, select, delete, panel, layered layout model, dependency view, JSON/YAML views, problems on nodes, live states on the canvas with actions. Model tests and browser stories, 390/768/1280 px and axe. | 01, 04, 05 |
| 10-E | Restart integration test; Website Maintainer template and its end-to-end run with the stand-in runtime; guide, references and README; evidence; review loop; rebuild. | 06, 07, all |

## Error cases

- A refused save shows every problem on its node and keeps the draft.
- A failed read of a workflow, its runs or its revisions is said where the content would be, never shown empty.
- A node that cannot run says why on the node ("blocked: the daily run budget is used up — wait for the next period or raise it").
- The module off: the Workflows page says so and no orchestration call is made.

## New dependencies

None (Q10-8). The alternative, `@xyflow/react` with `elkjs` or `dagre`, would need its own justification here.

## Questions for the owner

- **Q10-1 (C1-C3).** Spec mappings. Recommended: correct SPEC.md:101-102, 191, 202 and 209 so AOO-10 is the designer; move AOO-02-15 and AO-9-03/05 to PLAN-12. Alternative: add them to phase 10 as an extra interfaces slice.
- **Q10-2 (C4).** Conditions and triggers. Recommended: no new node kinds; guards on edges over recorded outcomes and schema-validated output fields, and a workflow as a schedule or event target. Alternative: first-class `condition` and `trigger` node kinds (lifts part of the SPEC.md:202 deferral).
- **Q10-3 (U3).** Structured outputs. Recommended: a declared output schema, validated on the runtime's result before redaction; only the validated object is stored. Alternative: the agent reports its output with an `ax run output` command authenticated by its run token.
- **Q10-4 (C5).** Node states. Recommended: `queued` and `approval-required` derived from the run, plus a node state `blocked {reason}` for retryable refusals. Alternative: keep failing the node on any refusal.
- **Q10-5 (U6).** Retry and restart. Recommended: per-node `retries`, `workflowRetry`, attempts in the key, a cancelled node cancels the workflow, and a leased, fenced `advance`. Alternative: automatically re-run only nodes that were `interrupted` (preparing) and leave the rest to a person.
- **Q10-6 (C7).** Website Maintainer. Recommended: a workflow template inspect → update → validate → approve → deploy with structured outputs and guards, started by its schedule and `spec.updated`, deploy as a stand-in in tests. Alternative: keep Website Maintainer as agent plus schedule and make the spec-updated review workflow (without its loop) the reference.
- **Q10-7 (C6).** Budgets and permissions. Recommended: check the agents' existing grants and limits; a workflow budget waits for AOO-11-05. Alternative: add `maxCostUsd` per workflow now, reserved as a sum.
- **Q10-8.** Graph library. Recommended: none; SVG with pointer events and a tested layered layout. Alternative: `@xyflow/react` plus `elkjs` or `dagre`.
- **Q10-9.** Positions and source. Recommended: an optional `layout` block versioned with the workflow, JSON and YAML views of the canonical form, unknown keys refused on save. Alternative: automatic layout only, and the source text kept verbatim.
