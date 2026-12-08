# SPEC-08: structured agent editor

Master spec: [SPEC.md](SPEC.md) · Plan: [PLAN-08.md](PLAN-08.md) · Previous: [SPEC-07.md](SPEC-07.md)

Status: **approved by the owner on 2026-12-04**, with the answers Q8-1 "Policy path", Q8-2 "Off for all", Q8-3 "Restrictive new-agent defaults", Q8-4 "Readiness without auth probe" and Q8-5 "YAML": U1, C1, U6, U5 and U8 stand as written. Scope: the owner's instruction "Continue" after phase 07 (2026-12-04), which follows PLAN-08. Everything is built in the headless admin (`crates/ax-admin/web-ui`) and slim ax (`crates/ax-mcp`, `crates/ax-orchestrator`, `crates/ax-policy`, `crates/ax-cli`); `slim-ax-only` applies.

## Audit (base `66e32d28`)

Paths: orch = `crates/ax-orchestrator/src`, srv = `crates/ax-mcp/src/remote/orchestration.rs`, UI = `crates/ax-admin/web-ui/src`.

| # | Gap | Where | Rows |
|---|---|---|---|
| G1 | **No structured editor.** Run settings are one JSON textarea (`AgentEditor`); the Policy page's Edit dialog has name, model, description, tools, maxTurns, enabled and body; the Definition tab is read-only. The model already has fields for every section except Scheduling (schedules are their own records) and Version history (a read, `agentHistory`). | `UI/pages/orchestrationEditors.tsx:138`, `UI/pages/agents.tsx:~515`, `orch/model.rs:327` | 01 |
| G2 | **Two write paths for one agent.** The Policy Edit dialog saves through `ax_policy_manage` (works with the module off, keeps unknown frontmatter keys, sends no `basedOn`, checks a taken id only in the browser); Edit run settings saves through `agentSave` (typed, refused while the module is off). Both end in the same policy file. | `agents.tsx:551`, `ax-mcp/src/orchestration_host.rs:93-150`, `ax-mcp/src/tools.rs:3191` | 01, 06, 07 |
| G3 | **Context is always prompt-matched.** A run's context comes from the preflight engine (SPEC-05 X19): prompt-matched rules (always-apply rules too) and three recalled memories, plus what the agent names. `memory.scopes` is ignored. There is no preview: the context exists only inside a run (`runSnapshot` after it). Selector search data is not served by `ax_orchestration`. | `ax-mcp/src/tools.rs:1146-1270`, `orchestration_host.rs:24-39` | 02 |
| G4 | **Readiness is detection only.** `vendors` returns installed and version; nothing reports authenticated or verified; every matrix cell is `not_verified` (SPEC-06 V3/V4); there is no model list per vendor; only `claude` can run (`RUNTIME_VENDORS`). | `orch/vendor.rs:193`, `orch/exec.rs:57`, `orch/data/vendor-capabilities.json` | 03 |
| G5 | **No effective-permissions read.** `unenforced_controls(agent, enforced)` exists in the engine but no action serves it. Defaults are restrictive for filesystem, network, git and deploy; not for tools (unset = all), approval (off), timeout, retries and budget (unlimited). | `orch/exec.rs:18,125`, `orch/narrow.rs:9-46` | 04 |
| G6 | **Templates: list and install only.** No search, no preview, no install under another id (`new_id: None`), no remote duplicate (`ax agent clone` is CLI-only); the UI hint "installed … with no vendor" is out of date. | `orch/templates.rs:11`, srv:742-770, `UI/pages/orchestrationEditors.tsx:202-219` | 05 |
| G7 | **Unknown keys are lost or fatal.** `AgentDefinition` and every sub-struct are `deny_unknown_fields`: an unknown key in a save is refused; unknown top-level frontmatter keys survive on disk but are invisible in the `agent` read; an unknown nested key in a file (`permissions.foo`) makes the agent unreadable and unrunnable. No YAML in the admin (Rust has `serde_yaml`). | `orch/model.rs:74-327`, `orch/policy_view.rs:17,103,178` | 06 |
| G8 | **Concurrency on one path only.** `agentSave` has `create`/`basedOn` with `exists`/`conflict` (phase 07, tested). `ax_policy_manage get` returns no version and its save has no server-side `create`. | srv:104-140, `ax-policy/src/agents.rs:208` | 07 |
| G9 | **The run form is a prompt only.** `runStart {id, prompt}`; the remote has no `vendor` or `acceptUnenforced` (the CLI has both); no validate, preview or estimate action. Cost is bounded: the queue reserves `budget.maxCostUsd` or the machine default against the period limits. | srv:656, `orch/runs.rs:914-935`, `ax-cli/src/commands/orch.rs:1298` | 08 |
| G10 | **Remote parity gaps.** CLI-only: `ax agent validate`, `ax agent clone`, `ax agent restore`, `templateInstall --id`. | `ax-cli/src/commands/orch.rs:62,104` | 05, 07, 08 |

## Conflicts with approved decisions

| # | PLAN-08 says | Approved before | Proposed |
|---|---|---|---|
| C1 | 08-02: "Nothing is injected by default." | SPEC-05 X19: a run's context comes from the preflight engine, which matches rules and memories by the description and prompt. | A per-agent switch `context.matching` (default **off**): with it off a run receives only what the agent names (skills, rules, specs, plans, memory selectors) and the rules marked always-apply by the team policy; with it on, today's prompt matching is added. **Q8-2** |
| C2 | 08-01: a Scheduling section in the agent editor. | Schedules are their own records (SPEC-04 mapping; SPEC-07 U6 Schedules tab). | The Scheduling section lists the agent's schedules and opens the existing schedule editor; no schedule field is added to the agent. |
| C3 | 08-01, 08-04: permissions and grants edited in the form. | SPEC-05 X15 (grants and widening are operator-only), X18 (global agents are not changed remotely). | The form shows every field; a field the key may not change is read-only with the reason; a refused save shows the server's text. Global agents open read-only. |
| C4 | 08-03: vendors shown as "authenticated" and "verified". | SPEC-06 V2–V4: detection runs documented version commands only; every cell is `not_verified` until the owner records a run (Q6-1). | Readiness shows installed (detection), runnable (`RUNTIME_VENDORS`) and the matrix state, which reads *not verified*; authentication reads *not checked*. No authentication probe. **Q8-4** |
| C5 | 08-06: source editing keeps unknown fields. | SPEC-04 R2: unknown keys stay in the file; the typed model refuses them. | The advanced source mode edits the agent's frontmatter and body (the policy path), where unknown top-level keys are kept; the typed model stays strict, and an unknown key **inside** a known section is refused at save with the key named, so the editor cannot make an agent unreadable. **Q8-1** |
| C6 | 08-07: optimistic concurrency. | SPEC-07 C4/U4: `agentSave` has it since phase 07. | Ticked here only with its own evidence, after the policy path gains it too (G8). |
| C7 | SPEC.md lines 101 and 201 map PLAN-08 to "Context, snapshot, replay" and AO-5-* to AOO-08. | The owner's phase numbering (PLANS.md, 2026-12-02). | Correct both lines in this phase. |

## Decisions

| # | Decision |
|---|---|
| U1 | **One editor, one write path (Q8-1).** The Policy Agents page's Definition tab becomes the structured editor for project agents. It saves through `ax_policy_manage` (works with the module off, keeps unknown top-level keys) with `version` in `get` and server-side `create` (refused with `exists`) and `basedOn` (refused with `conflict`). The Edit dialog and Edit run settings (the JSON `AgentEditor`) go. While the module is off the orchestration sections (Vendor and model, Permissions, Execution, Budget, Scheduling) are shown and saved as stored fields, with a note that nothing runs. |
| U2 | **Sections.** General (id, name, description, kind, parent, enabled), Instructions (body), Context (`context.matching`, `context.maxTokens`, `context.required`, memory), Skills and rules, Specifications and plans, Vendor and model (vendor, model, fallbacks, vendor overrides), Permissions (filesystem, network, git, deploy, tools, grants), Execution (timeout, retries, approval, keep worktree, env), Scheduling (the agent's schedules), Budget (cost, tokens, duration, turns), Version history (`agentHistory`, compare, restore), Advanced (list mode, metadata, source). Each section is a model module with `node --test` tests and one Playwright story per section that edits and saves (SPEC-07 U13). |
| U3 | **Context selection.** Pickers for skills, rules, specs, plans and memory tags, with search and filters (kind, scope, origin layer) from a new `contextOptions` read; each selected item shows whether it is set here or inherited (parent, project override, vendor override). `memory.scopes` is honoured. |
| U4 | **One preview action** `agentPreview {id | definition, vendor?, prompt?}` (read): the resolved agent with the layer each field comes from; the effective context built by **the same function a run uses** (a backend test compares a preview with the run's sealed manifest); effective permissions with `enforced: true/false` per control for the chosen vendor (`unenforced_controls`); the cost bound (the reservation the queue would make); readiness. Used by the editor's preview panel, the permissions section and the run dialog. |
| U5 | **Readiness (Q8-4).** Per vendor: installed (detection), runnable here (`RUNTIME_VENDORS`), the matrix state (*not verified* until recorded), authentication *not checked*. A vendor that is not runnable is shown and cannot be chosen for a run; it can still be stored. Models: free text with the vendor's documented examples from the matrix; no model catalog. |
| U6 | **Restrictive defaults for new agents (Q8-3).** A new agent made in the editor starts with `requiresApproval: true`, `timeoutSecs: 1800`, `maxTurns: 20`, `budget.maxCostUsd` = the machine default, no tools allowlist (shown as *all tools of the runtime*), filesystem read, network none, git and deploy off. Existing agents are not changed. |
| U7 | **Templates.** Search over name, description and tags; a read-only preview of the definition; Install under a chosen id (`templateInstall {id, newId}`); Duplicate an existing agent (`agentClone {id, newId}`, author); Customize = install and open the editor. Fix the "no vendor" hint. |
| U8 | **Source mode (Q8-5).** Advanced shows the frontmatter as YAML (or JSON) plus the body. Form and source share one draft object: switching keeps unknown top-level keys and their order. A property test: for any frontmatter with unknown keys, form → source → form returns the same object. A parse error keeps the draft and blocks Save with the line named. |
| U9 | **Run dialog.** Prompt; the preview (U4) for that prompt: context, effective permissions with the unenforced ones named, the cost bound, limits (turns, timeout), readiness; a vendor choice among runnable vendors; Start is disabled when validation fails (`agentValidate`, the same checks as a save) and asks to accept unenforced controls (operator only, `runStart {vendor, acceptUnenforced}`). After Start the dialog shows the run's state until it is queued or refused. |
| U10 | **Remote parity.** New `ax_orchestration` actions with CLI equivalents: `agentPreview`, `agentValidate`, `agentClone`, `agentRestore {id, version, basedOn}`, `contextOptions`; `templateInstall` gains `newId`; `runStart` gains `vendor` and `acceptUnenforced`. `ax_policy_manage` gains `version` in `get`, `create` and `basedOn`. Each is in the generated contract fixture (SPEC-07 U12). |

## Scenarios (each becomes a test, RED first)

1. Each section edits its fields and saves; reopening shows the saved values (one story per section).
2. Selecting two skills and one rule saves exactly those selectors; with `context.matching` off a run's sealed context holds exactly those plus the always-apply rules, and `agentPreview` returns the same set (backend test).
3. With `context.matching` on, a prompt-matched rule appears in the preview and in the run.
4. A vendor that is detected but not runnable is shown *not runnable* and cannot be chosen in the run dialog (model test against a readiness fixture).
5. For `claude`, network `allowlist` reads *cannot be enforced on this runtime*; tools reads *claimed, not verified* (model test and a browser check).
6. Templates: search narrows the list; preview shows the definition; install under a new id; duplicate an agent; customize opens the editor (browser story).
7. Form → source → form keeps unknown top-level keys (property test); an unknown key inside `permissions` is refused at save with the key named.
8. `ax_policy_manage`: `create` on a taken id → `exists`; a stale `basedOn` → `conflict`; the editor shows reload and compare (backend tests, browser story).
9. The run dialog shows the preview for the prompt, refuses Start on a validation error, and after Start shows the run queued; with the stand-in runtime it ends completed (browser story).
10. A key without the operator role sees grants read-only, and a save that widens is refused with the server's text.
11. Restoring a version stores a new version equal to the old one; a stale restore is refused with `conflict`.
12. A global agent opens read-only.

## What must not change

- The Policy Agents page works with the module off (SPEC-04 R8); no orchestration call is made while off (SPEC-02 B21/B23).
- Narrowing, grants and roles are decided by the server (SPEC-05 X13, X15, X18).
- Unknown top-level frontmatter keys stay in the file (SPEC-04 R2).
- The run's context is built by one function, and the sealed manifest records what a run received (SPEC-05 X19, X20).
- No paid runtime in any test; the stand-in `claude` is used.
- `crates/ax-web` and `crates/ax-desktop-client` are not touched.

## Slices

| Slice | Content | Rows |
|---|---|---|
| 08-A | Server: `ax_policy_manage` `version`/`create`/`basedOn`; `context.matching` and `memory.scopes` in the run context; `agentPreview`, `agentValidate`, `contextOptions`; nested unknown keys refused at save with the key named. CLI parity. | 02, 04, 06, 07 (server) |
| 08-B | Server: `agentClone`, `agentRestore`, `templateInstall {newId}`, `runStart {vendor, acceptUnenforced}`; readiness per vendor. CLI parity. | 03, 05, 08 (server) |
| 08-C | Editor model and sections: draft object, sections, restrictive defaults, source mode with the round-trip test. | 01, 04, 06 |
| 08-D | Context pickers and the preview panel; permissions with enforcement; vendor and model from readiness. | 02, 03, 04 |
| 08-E | Templates (search, preview, install as, duplicate, customize); version history with restore. | 05, 01 |
| 08-F | Run dialog; browser stories; widths and axe; site docs and README; evidence; review loop; rebuild of headless and admin. | 08, all |

## Error cases

- A refused save (`exists`, `conflict`, a narrowing refusal, the operator role, a global agent): the server's text, the draft kept, with what to do.
- A parse error in source mode: the line named, Save blocked, the draft kept.
- A preview or readiness read that fails: said where the preview would be; Save is not blocked by it; Start is.
- The module off: the orchestration sections are stored fields with a note; no preview, no run.

## New dependencies

- `yaml` (web-ui, runtime dependency, about 100 kB, no dependencies of its own) for the YAML source mode, if Q8-5 is answered "YAML". Nothing else.

## Questions for the owner

- **Q8-1 (U1, C5).** One editor and one write path. Recommended: the structured editor on the Policy Agents page saves through `ax_policy_manage` (frontmatter; works with the module off; keeps unknown keys), which gains `version`, `create` and `basedOn`; the Edit dialog and the JSON Edit run settings editor go. Alternative: save through `agentSave` (typed; refused while the module is off).
- **Q8-2 (C1).** Row 02 says nothing is injected by default; SPEC-05 X19 matches rules and memories by prompt. Recommended: a per-agent `context.matching`, default off, so a run receives only what the agent names plus always-apply rules; existing agents get the new default too (a behaviour change, named in the changelog). Alternative: default on for existing agents, off for new ones.
- **Q8-3 (U6).** Restrictive defaults for new agents: approval required, 30 min timeout, 20 turns, the machine's default cost cap, filesystem read, network none. Recommended: yes, for new agents only.
- **Q8-4 (C4, U5).** Readiness: installed, runnable, *not verified*, authentication *not checked*; no authentication probe and no model catalog. Recommended: yes.
- **Q8-5 (U8).** Source mode as YAML (adds `yaml` to the admin) or JSON only (no new dependency). Recommended: YAML, as the agent files are YAML frontmatter.
