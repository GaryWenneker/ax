# P13 plan: AX Admin, settings and management interface (model-free parts; Learned Memory model management deferred)

Status: APPROVED with owner answers (OD-35, all recommendations taken). Implemented and audited without a build (OD-33).

Spec: rev 1.1, P13.A–H and the P13 acceptance criteria; §0.1 (opt-in, no silent transfer, isolation, discoverable mappings); §3 (distinct states, administrative access permission-controlled on every transport); §5.1–5.3 (provenance, conflicts, lifecycle states); §6.1 (the AX Admin profile); §6.2 (logical configuration); §6.5 (AX Admin design); §1.6 (Pink Gate PAUSED).

Owner decisions:
- OD-26: the feasibility gate is `not_measured`, so P09–P11 and every Learned Memory part of P13 that needs a learned model are deferred. No model is downloaded, trained, approved or activated.
- OD-30: the generic REST route serves `ax_learned_memory`; routing (P12.E) is opt-in, non-learned only.
- OD-31: the remote host enforces a project's `transports` setting.
- OD-33: P13 is planned, implemented and audited by reading only. Its status stays "implemented, audited, not built" until the one combined P13–P15 boundary build.

ADRs:
- 001: registry (every new action or capability is a registry entry first)
- 002: error taxonomy
- 003: REST is the generic route over the remote MCP pipeline; ax-web `/api/*` is not extended
- 004: learned memory is advisory
- 007: machine decides, project restricts
- 010: ax-repo governance is internal unless a project opts in

Runtime boundary (ADR table, `adr/P01-G-adrs-and-threat-model.md:13–14`): AX Admin is `crates/ax-admin` plus `crates/ax-admin/web-ui`, with "views and actions through remote MCP tools with scope checks" and no direct database access. Old ax (`ax-web`, `ax-desktop-client`) gets nothing new.

Threats: T1 (derived knowledge across users), T7 (a denied operation retried over another transport), T8 (ax-web REST, not extended), T14 (credentials), T16 (learned output reaching policy).

Auditors: integration, security, architecture, regression, and an independent specification validator (L5 under OD-03).

Input: `060e05e6` (OD-33 recorded; P12 boundary build under OD-32 not yet closed in `execution/state.json`). Date 2026-12-08.

## Scope under OD-26

| Step | In this phase | Deferred (reason) |
|---|---|---|
| P13.A settings | Learned memory and training switches in the existing Settings page (through `ax_settings`, machine decides, project restricts); real states from `ax_capabilities`; seeding instruction status per transport and repair in the existing "Skills & rules" section | Nothing. `enable`/`disable` stay no agent operation (`ENABLE_DISABLE_REASON`, `crates/ax-capability/src/deferred.rs`): the switch is a setting |
| P13.B overview | Learned Memory overview: on/off and why, store counts by status, training-eligible count, open conflicts, last run, limits, provider availability (resolved `memoryProviders`), hardware and training gate | Model inference health, active model version, learned latency and fallback counts (no model exists; P09/P10) |
| P13.C inspection | Paged knowledge records (new read action `list`), one record with lineage, conflicts with resolve, datasets with manifest, quality report and items with evidence | Nothing model-specific |
| P13.D training | Job list with progress, CPU and wall time, checkpoints, failures and events; cancel; start (owner question 6) | Scheduler controls (P11: depends on P08 feasibility and P09) |
| P13.E models | Read-only list of stored evaluations and the feasibility record, labelled `not_measured` | Registry, evaluation comparison against a learned model, approval, activation, rollback (P09; `models_*` already in `DEFERRED_OPERATIONS`) |
| P13.F routing and architecture | Inspection of the P12.E non-learned routing (resolved config, order, warnings); a components panel that shows which optional parts are on, off or deferred | Learned routing and claim verification (P10); benchmarks (P15; `benchmark` already deferred) |
| P13.G governance | Admin action log (separate from the call log); read-only governance view of an opted-in project's state file; Pink Gate shown PAUSED | Nothing. No activation, scoring or threshold code is added |
| P13.H validation | Permissions per action and transport, disabled and deferred states, log isolation, accessibility checks, end-to-end flows for the in-scope parts | Learned-model rows: recorded NOT_APPLICABLE with the OD-26 reason |

The deferred parts are not shown as pages. They appear once, on the Learned Memory overview, as "deferred" rows with step and reason taken from the registry (decision 3). That meets "no misleading enabled feature when deferred".

## Does P13 need changes to `crates/ax-web` or `crates/ax-desktop-client`?

No. Nothing in scope writes, moves or deletes a file there, and nothing makes ax-admin depend on them.

Evidence:
- **The spec names AX Admin, not the Command Center.** §6.1 lists "AX Admin" as its own profile. §6.5 says "integrate with existing navigation, theming, architecture and settings rather than rebuilding unrelated UI": the existing navigation and settings are ax-admin's (`crates/ax-admin/web-ui/src/pages.ts`, `pages/settings.tsx`).
- **The accepted ADR boundary.** `adr/P01-G-adrs-and-threat-model.md:13` places AX Admin in `crates/ax-admin` + `web-ui`; `:14` gives old ax (`ax-web`, `ax-desktop-client`) "nothing new". ADR-003 (`:38`) keeps ax-web `/api/*` unextended (T8, `:85`).
- **The repository rule.** `.agents/rules/slim-ax-only.mdc` (CRITICAL, position 0): new work goes to slim ax or "the headless admin: `crates/ax-admin`, with its `web-ui`"; writing old ax is forbidden.
- **The assessment.** P01-F112 (`assessment/P01-A-B-architecture.md:201`): "UI work goes only in `crates/ax-admin/web-ui`"; `:64` and `:88–90` say the same.
- **ax-admin is independent of old ax.** Its runtime dependencies are `ax-remote-client` and `ax-utils` only (`crates/ax-admin/Cargo.toml`); `vite.config.ts` says it "shares no code with the Command Center".
- **No existing surface there.** `grep -ril "seeding|learned"` over `crates/ax-web/src`, `crates/ax-web/web-ui/src` and `crates/ax-desktop-client` finds only an unrelated `pipelineState.test.ts`.

One observation, not a change: `crates/ax-admin/build.rs:24–26` still declares `cargo:rerun-if-changed=../ax-web/web-ui/{src,package-lock.json}`, left from an old `@cc` alias. It is a rebuild trigger, not a dependency. P13 leaves it (P5).

No owner question is needed for this point. The UI work goes into `crates/ax-admin/web-ui`, and the server side goes into slim ax (`ax-mcp`, `ax-capability`, `ax-knowledge`, `ax-global-db`, `ax-cli`).

## Facts this plan rests on

- **AX Admin today.**
  - A loopback server proxies `POST /api/remote/tools/{name}` to remote MCP (`crates/ax-admin/src/server.rs:287–307`).
  - It has 36 page components (`web-ui/src/pages/`). Navigation is data: `PAGES` in `pages.ts`. A page shows when the server lists one of its tools, and a module page shows only while its module is on (`modulesModel.ts`; only `orchestration` exists).
  - Model logic sits in `*Model.ts` files with `node --test` tests listed in `package.json`. Playwright e2e lives in `web-ui/e2e/` and runs only through `tools/ax-admin-e2e.sh`.
  - There is no Learned Memory, admin-log or governance page.
- **Settings are schema-driven.**
  - `ax_settings` (`crates/ax-mcp/src/settings_tool.rs`) returns `settings`, a `schema` (key, group, label, type, scope `machine`/`project`, bounds) and `status.modules.orchestration`.
  - The page renders rows from the schema and shows a module banner (`settings.tsx:321–328, 721`). The orchestration rows are the precedent for "machine decides, project restricts". An agent run (`AX_RUN_ID`) may not change them (`settings_tool.rs:198`).
  - `ax settings` (CLI) calls the same engine (`crates/ax-cli/src/commands/settings_cmd.rs:11, 39`), so the engine cannot tell the CLI from the local stdio MCP server today.
- **The Learned Memory gate.**
  - Learned memory is on only when `memoryProviders.enabled` and `memoryProviders.providers.learned` are both true (`crates/ax-knowledge/src/config.rs:1–12, 73–79`).
  - `memoryProviders.enabled` also switches on P12.E recall routing (`crates/ax-memory/src/provider/route.rs:5–11`). The two are coupled (owner question 2).
  - Training adds `learnedMemory.training.enabled` and a machine-only `trainer.command` (`crates/ax-training/src/config.rs:11–22`).
- **`ax_learned_memory`.**
  - It has 15 actions (`crates/ax-capability/src/actions.rs:134–176`); 9 read with any project grant (`crates/ax-mcp/src/tools.rs:6398`).
  - There is no paged record list. The store has a caller-checked `list` (`crates/ax-knowledge/src/store.rs:982`) that no service calls. It filters visibility after the page is read, so a page can come back short.
  - `StoreSummary` has no training-eligible count (`store.rs:251`). Records carry `training_eligible` (`model.rs:363`).
  - Jobs carry progress, checkpoints, CPU and wall seconds, failure reason and events (`crates/ax-training/src/jobs/model.rs:210–245`).
  - Remotely, admins always see the tool. Non-admins see it only while it is on (`remote/server.rs:870–879, 3376–3384`).
- **Seeding.** `ax_seeding` has `list|plan|apply|export|import|remove_internal|integrations` (`tool_schemas.rs:343`). Instruction verification and repair exist only in `ax-policy` (`verify_ide_bootstrap`, `sync_ide_bootstrap`, `ide_seed.rs:1931, 1977`), reached by `ax policy sync [--fix]` and `ax doctor`. No MCP action exposes them.
- **Admin logs.**
  - The admin's "Call log" page reads `ax_logs`, the MCP call log from `ax_usage`: operational rows, every tool.
  - Administrative actions are written to `security_audit_log` in the machine's global DB (`ax_global_db::access::audit`, `access.rs:1383`; `admin_audit`, `remote/server.rs:1232`). This happens only for access, intelligence writes, policy review/share/pack, server stop, sign-in and plugins.
  - `ax_settings set`, `ax_seeding` writes and `ax_learned_memory` admin actions write no audit row.
  - Nothing reads the table except tests.
- **Discovery.** `ax_capabilities` (P12) reports per capability and action the states `available|disabled|unsupported|deferred|unavailable|prohibited` and the deferred operations. Over remote it adds the caller's grants (`crates/ax-mcp/src/capabilities.rs`).
- **Governance.** Pink Gate exists only as data in `execution/state.json` and text in seeded rules (`crates/ax-policy/src/instructions/sections.rs:228`). "No code reads it" (`EVIDENCE.md`, P00.G). ADR-010: governance is internal unless a project opts in.
- **Builds.** `crates/ax-admin/build.rs` runs `npm ci`/`npm run build` unless `AX_SKIP_WEB_BUILD=1`. The boundary builds so far set it, so cargo never type-checks the web UI.
  - The last recorded web-ui check: typecheck exit 2 with 10 pre-existing errors in `memoryModel.test.ts` (P02-I-F009, `EVIDENCE.md:144`); tests exit 0.

## Decisions (within the spec and OD-26)

1. **Learned memory and training switches are settings (P13.A).** `ax_settings` gains a `learned` group.
   - Machine rows: `memoryProviders.enabled` ("Memory provider layer", which also routes recall, P12.E), `memoryProviders.providers.learned` ("Learned memory") and `learnedMemory.training.enabled` ("Training").
   - Project rows, restrict only: "Allow learned memory in this project" (`ax.json` `memoryProviders.providers.learned: false`) and "Allow training in this project" (`learnedMemory.training.enabled: false`).
   - `trainer.command`, `trainer.workingDir`, `baseModels`, `allowExternalTraining` and every limit stay machine-file only. `get` shows them read-only (`readOnly: true`) with their effective values; no `set` touches them. A remote write of a process argv would be remote code execution.
   - `get` adds `status.modules.learnedMemory`, read by the gate code itself:
     - `{enabled, reason, training: {enabled, reason}, providers: {enabled, kinds, order, timeoutMs}, warnings}`.
   - Writes of the learned keys are refused from an agent run and, subject to owner question 1, from the local stdio MCP server. They are allowed from the CLI and from remote MCP with the admin grant. `settings_tool` takes an explicit origin (`Cli | LocalMcp | Remote`) so the engine can tell them apart.
2. **Seeding status and repair (P13.A, §6.5 Agent Seeding).** `ax_seeding` gains two actions:
   - `instructions` (read) returns `verify_ide_bootstrap` per surface (label, ok, issues) and the instruction state per transport from discovery.
   - `repair` (write) runs `sync_ide_bootstrap(fix = true)` and never forces: an edited block or file is reported, not replaced.
   - The CLI mappings are the existing `ax policy sync` and `ax policy sync --fix`.
   - `seeding_writes` counts `repair` as a write.
3. **Deferred sections are data.** `ax-capability` gains `DEFERRED_SECTIONS`, the admin sections a learned model would need, each with step and reason:
   - models and approval (P09);
   - evaluation comparison (P09/P15);
   - scheduling (P11);
   - learned routing (P10);
   - benchmarks (P15).
   `ax_capabilities` reports them under `deferredSections` (an additive field, so `DISCOVERY_VERSION` stays 1). The admin renders deferred rows only from this answer and has no hand-written list. No action, CLI word or route is added for them.
4. **Paged knowledge inspection (P13.C).** `ax_knowledge::service::list` takes `status`, `type`, `after`, `limit` (≤ 200) and returns `{records, next}`. It reads until it has `limit` visible records or the store ends, so hidden records never shorten a page silently. It reports `hidden` as a count.
   - Invalidated and quarantined records keep no text.
   - New read action `list` on `ax_learned_memory` (ActionSpec, schema enum, `LEARNED_MEMORY_READ_ACTIONS`) and `ax learned-memory list [--status --type --after --limit --json]`.
   - `StoreSummary` gains `training_eligible` (a count, additive).
5. **Admin action log (P13.G, AC "log view shows AX administrative actions").**
   - **Writing.** The remote server writes one `security_audit_log` row after each successful admin write of `ax_settings set` (the changed keys only, never values), `ax_seeding` writes (the action), and the `ax_learned_memory` admin actions (`consolidate`, `resolve`, `dataset_build`, `train`, `train_cancel`, `evaluate`: action and job or dataset id only). Every row carries `details.project` and `via`. A refused admin call writes a `denied` row, as `ax_access` already does.
   - **Reading.** New capability `ax_admin` (registry: Unlisted, `RemoteTier::Admin`, read-only, actions `log` and `governance`; owner question 3), in a new `crates/ax-mcp/src/admin_tool.rs`.
     - `log` returns rows of this project only (`details.project` equals the served project id), newest first, paged by row id, with `subject_type` and event filters.
     - Machine-level rows without a project (access, sign-in, server) are not returned; the Access settings own them.
     - The row details contain action names and ids only.
     - `ax_global_db::access::audit_list` is the reader.
   - **Transports.**
     - CLI: `ax admin log [--project] [--json]` and `ax admin governance [--json]`.
     - REST: the generic route, because `ax_admin` is remote-served.
     - Local stdio MCP: a stated `ActionSpec` exception (the admin console reads it over remote; on the machine the CLI reads it).
6. **Governance view (P13.G).** `ax_admin governance` reads the JSON file named by the project's `ax.json` `governance.stateFile`.
   - The path must be relative, inside the project, at most 1 MiB, and is read only.
   - It returns the phases (id, title, status, steps) and the owner-decision ids.
   - Pink Gate is reported from code as the constant `{status: "PAUSED", threshold: null, scoringEnabled: false, automaticActivation: false, automaticCorrectiveRounds: false}`. When the file says otherwise, a warning names the difference; nothing reads the file's value as a switch.
   - Without `governance.stateFile` the answer is `disabled` with that reason (ADR-010).
   - P13 does not change this repository's `ax.json` (owner question 5).
7. **Training controls (P13.D).** The Training page uses the existing actions only: `hardware`, `train_status` (list and one job with events) and `train_cancel`.
   - Start follows owner question 6: the recommended form is `train` with `dryRun` (plan) and a Start button that is enabled only while the training gate is open. When the gate is closed, the button is disabled and shows the gate's reason.
   - The trainer's own text is never shown (as in P08).
   - No scheduler control is drawn; scheduling is a deferred row (decision 3).
8. **The Learned Memory section of AX Admin.** New nav group "Learned memory" with these pages:
   - Overview (always, for anyone who can see the tool): states, counts, provider availability, deferred rows, components;
   - Knowledge (list, record, lineage);
   - Conflicts;
   - Datasets;
   - Training;
   - Evaluations (read-only, `not_measured` shown).
   Every page but Overview belongs to a new module `learnedMemory` and is hidden while learned memory is off (AC "feature-specific sections controlled by settings"). Every write button is disabled without the admin grant (`Tool.admin`, `hasAdminAccess`) and still refused by the server (T7).
   - **Learned versus verified.** Records are labelled "derived (advisory)" with their lineage to the source records. Dataset answers are labelled "generated" with their evidence ids, and the evidence is linked. Nothing on these pages is styled as a verified fact (AC "learned claims distinct from verified evidence", ADR-004).
   - **Components panel.** It is derived only from `ax_capabilities` and `status.modules`: memory provider layer, learned memory, training, routing, orchestration, intelligence, offline, replication, each on, off, unavailable or deferred (AC "architecture reflects actual enabled features").
9. **New pages outside the section.**
   - Activity → "Admin log" (`ax_admin` `log`): AX administrative actions only. It sits beside the unchanged "Call log" (operational).
   - System → "Governance" (`ax_admin` `governance`): shown only when the answer is not `disabled`. Pink Gate is shown as a PAUSED badge with no control.
10. **Seeding and docs.**
    - The registry-generated MCP/CLI/REST reference picks up `ax_admin` and the new actions. No hand-written instruction copy is added.
    - The Learned Memory seeded section mentions `list`.
    - The managed-block versions are bumped where the generated text changes.
    - `docs/PARITY.md` (golden) is regenerated once at the boundary (`AX_UPDATE_GOLDEN=1`, as OD-32).
    - Docs: `docs/LEARNED_MEMORY.md` (admin section, settings keys), `docs/REST.md` (`ax_admin`), and `docs/specs/ax-admin/` (a note on the new pages).

## Owner questions

1. Who may switch learned memory and training on?
   - Recommended: `ax_settings` from the CLI (`ax settings set`) and from remote MCP with the admin grant (AX Admin); refused from the local stdio MCP server and from agent runs. This keeps `ENABLE_DISABLE_REASON` true: no agent call switches it.
2. `memoryProviders.enabled` also turns on P12.E recall routing. Keep the coupling and show two rows ("Memory provider layer" with that effect in its description, and "Learned memory" that needs it), or decouple the learned gate from the layer?
   - Recommended: keep it and show two rows. Decoupling changes the P06 gate and the P12.E contract, which is outside P13.
3. The admin action log reader: a new read-only capability `ax_admin` (actions `log`, `governance`; remote MCP, CLI `ax admin`, REST by the generic route, local MCP as a stated exception), or a new `ax_access` action `audit.list`?
   - Recommended: `ax_admin`. `ax_access` is permission-sliced by team, clients and nodes, and the log is per project.
4. Which admin writes get new audit rows?
   - Recommended: `ax_settings set` (keys only), `ax_seeding` writes, and the six `ax_learned_memory` admin actions, plus refusals. Values and arguments are never stored. Other admin-tier tools keep their current behaviour.
5. Governance view: opt-in through `ax.json` `governance.stateFile`, with Pink Gate always reported PAUSED from code. Should P13 also set `governance.stateFile` in this repository's `ax.json`?
   - Recommended: opt-in as designed. Leave this repository's `ax.json` unchanged in P13; the owner sets it when wanted.
6. May AX Admin start a training job?
   - Recommended: yes, but only while the training gate is open (a trainer is configured on the machine). Offer the dry-run plan, and show a disabled Start with the reason otherwise. Cancel is always offered for a running job.
   - Alternative: read-only, with cancel only.
7. OD-33 combined boundary build: add ax-admin, the web UI and Playwright?
   - Add `cargo test -p ax-admin` (with `AX_SKIP_WEB_BUILD=1`) and `ax-global-db` to the crate set.
   - Add `npm ci && npm run typecheck && npm test` in `crates/ax-admin/web-ui`. This needs npm registry access; the 10 typecheck errors of P02-I-F009 count as the baseline.
   - Do not run the Playwright e2e (it needs Chrome and full builds of ax and ax-admin through `tools/ax-admin-e2e.sh`); record it NOT_RUN.
   - Recommended: yes to all three.
8. Accessibility (P13.H): add an automated checker such as `@axe-core/playwright`?
   - Recommended: no new dependency. Use role and label assertions in the model tests and the new e2e spec, and a static checklist in the audit: labelled controls, keyboard reachability, status not by colour alone, focus after dialogs.
9. `DEFERRED_SECTIONS` in `ax-capability`, reported by `ax_capabilities` (decision 3)?
   - Recommended: yes. One source for the deferred rows, so the admin cannot claim a feature that is not built.

## Rounds

| Round | Steps | Owner files | Content |
|---|---|---|---|
| P13-R01 | A, C, G contracts | `crates/ax-capability/src/{lib.rs,actions.rs,deferred.rs}` | `ax_admin` entry; `LEARNED_MEMORY_ACTIONS` + `list`; new `SEEDING_ACTIONS` (with `instructions`, `repair`) and `.with_actions` on `ax_seeding`; `ADMIN_ACTIONS` with the local-MCP exception; `DEFERRED_SECTIONS`; unit tests. Merged first: it fixes the names R02–R08 use |
| P13-R02 | A (settings) | `crates/ax-mcp/src/settings_tool.rs`; `crates/ax-cli/src/commands/settings_cmd.rs` (passes `Cli`) | Decision 1: rows, read-only machine rows, `status.modules.learnedMemory`, origin check, tests |
| P13-R03 | A (seeding), B, C | `crates/ax-knowledge/src/{service.rs,store.rs}`; `crates/ax-mcp/src/{tools.rs,tool_schemas.rs,capabilities.rs}`; `crates/ax-cli/src/commands/learned_memory.rs` | Decisions 2, 3 (`deferredSections` in discovery) and 4 |
| P13-R04 | G | `crates/ax-global-db/src/access.rs` (`audit_list`); new `crates/ax-mcp/src/admin_tool.rs`; `crates/ax-mcp/src/lib.rs` (module line); `crates/ax-mcp/src/remote/server.rs` (dispatch of `ax_admin`, audit hook after admin writes); new `crates/ax-cli/src/commands/admin_cmd.rs`; `crates/ax-cli/src/commands/mod.rs`; `crates/ax-cli/src/main.rs` (clap entry only) | Decisions 5 and 6 |
| P13-R05 | UI skeleton | `crates/ax-admin/web-ui/src/{pages.ts,pages.test.ts,modulesModel.ts,modulesModel.test.ts,App.tsx,pages/index.tsx}`, `package.json` (test list); stub files `learnedMemoryModel{,.test}.ts`, `adminLogModel{,.test}.ts`, `governanceModel{,.test}.ts`, `pages/{learnedMemory,adminLog,governance}.tsx` | Page ids, routes, groups, the `learnedMemory` module read from `ax_settings` `status.modules`, placeholder components and one trivial test per new model file. Every shared web-ui file is changed here only |
| P13-R06 | B, C, D, E, F (UI) | `learnedMemoryModel{,.test}.ts`, `pages/learnedMemory.tsx`, new `styles/pages/learnedMemory.css` | Decisions 3, 7 and 8: overview, components panel, knowledge, conflicts, datasets, training, evaluations, labels |
| P13-R07 | A (UI) | `pages/settings.tsx` (learned banner only), `settingsModel{,.test}.ts`, `pages/settingsSeeding.tsx`, `seedingModel{,.test}.ts` | Decisions 1 and 2 in Settings: the banner, disabled rows with reasons, instruction status per transport, repair with plan and confirm |
| P13-R08 | G (UI) | `adminLogModel{,.test}.ts`, `pages/adminLog.tsx`, `governanceModel{,.test}.ts`, `pages/governance.tsx`, `pages/overview.tsx` (one Learned Memory tile) | Decision 9 |
| P13-R09 | H | new `crates/ax-mcp/tests/{p13_admin_settings,p13_admin_log,p13_governance,p13_learned_list}.rs`; new `crates/ax-admin/tests/learned_memory.rs`; new `crates/ax-cli/tests/p13_admin_cli.rs`; new `crates/ax-admin/web-ui/e2e/learnedMemory.spec.ts`; docs (decision 10) | Cross-crate scenarios and docs |
| P13-R10 | audit | — | Read-only code audit (integration, security, architecture, regression) and spec validation (L5 under OD-03) at a recorded commit |
| boundary | — | — | None now (OD-33). Part of the combined P13–P15 build after the owner's yes; owner question 7 sets its P13 additions |

Order and parallelism:
- **Wave 1:** R01 alone.
- **Wave 2:** R02, R03, R04 and R05 in parallel. Their files are disjoint:
  - `settings_tool.rs` is only in R02;
  - `tools.rs`, `tool_schemas.rs` and `capabilities.rs` are only in R03;
  - `remote/server.rs`, `lib.rs` and `main.rs` are only in R04;
  - every shared web-ui file is only in R05.
  The only semantic link is the audit hook in R04 naming R01's action lists, which R01 fixed.
- **Wave 3:** R06, R07 and R08 in parallel after R05 and after the Rust round whose answer each one reads (R06 after R03; R07 after R02 and R03; R08 after R04). Their files are disjoint.
- **Wave 4:** R09.
- **Then:** R10.

Each round ends with the §1.4 rebase checkpoint. Nothing in `crates/ax-web`, `crates/ax-desktop-client` or `.github/workflows` is touched. Neither `SPEC.md` nor `SPEC-AMENDMENTS.md` is changed. No cargo, npm or other build runs (OD-33).

## Tests per round

Rust unit tests live in the file's `#[cfg(test)]` module unless a path is given. Web model tests use `node --test`.

| Round | Test (file) | Proves |
|---|---|---|
| R01 | `ax_admin_is_admin_tier_read_only_and_remote_served`, `learned_memory_list_is_a_read_action_with_cli_mapping`, `seeding_actions_cover_the_schema_enum_and_repair_writes`, `deferred_sections_name_a_step_and_reason_and_no_action`, `no_deferred_section_is_an_action_of_any_tool` (`crates/ax-capability/src/{lib,actions,deferred}.rs`) | AC02, AC07 |
| R02 | `m6_learned_rows_default_to_off_with_machine_scope`, `m7_learned_switch_is_saved_in_the_machine_file_and_keeps_other_keys`, `m8_a_project_restricts_learned_memory_and_training_never_enables`, `m9_trainer_command_and_limits_are_read_only`, `m10_status_reports_the_gate_the_knowledge_code_reads`, `m11_learned_keys_are_refused_from_an_agent_run_and_the_local_mcp_server`, `m12_cli_origin_may_switch_learned_memory` (`settings_tool.rs`) | AC01, AC02 |
| R03 | `list_pages_by_visible_records_and_counts_hidden`, `list_never_returns_text_of_invalidated_or_quarantined`, `summary_counts_training_eligible_records` (`crates/ax-knowledge/src/store_tests.rs`, `service.rs`); `learned_memory_list_action_answers_and_is_read_only`, `seeding_instructions_reports_each_surface`, `seeding_repair_never_forces_an_edited_block`, `discovery_reports_deferred_sections` (`tools.rs`, `capabilities.rs`); `learned_memory_list_json_shape` (`learned_memory.rs`) | AC02, AC04, AC07 |
| R04 | `audit_list_filters_by_project_and_pages_by_id` (`ax-global-db/src/access.rs`); `admin_log_returns_only_this_projects_admin_rows`, `admin_log_rows_hold_no_arguments`, `governance_disabled_without_state_file`, `governance_path_must_stay_inside_the_project`, `governance_reports_pink_gate_paused_whatever_the_file_says`, `governance_warns_on_a_non_paused_file` (`admin_tool.rs`) | AC03, AC06 |
| R05 | `learned pages hidden while the module is off`, `learned overview visible to a reader while off`, `admin log page needs ax_admin`, `governance route resolves` (`pages.test.ts`); `learnedMemoryOn reads status.modules` (`modulesModel.test.ts`) | AC01 |
| R06 | `overview states come from the server only`, `deferred rows come from deferredSections`, `components panel marks deferred and off parts`, `records are labelled derived with lineage`, `dataset answers are labelled generated with evidence`, `write actions disabled without admin`, `start disabled with the gate reason` (`learnedMemoryModel.test.ts`) | AC01, AC02, AC04, AC05, AC07 |
| R07 | `learned banner reads status.modules.learnedMemory`, `read-only machine rows are not editable`, `layer row explains recall routing` (`settingsModel.test.ts`); `instruction status per surface and transport`, `repair plan lists blocked edited blocks` (`seedingModel.test.ts`) | AC01, AC02 |
| R08 | `admin log rows read action and subject only`, `admin log pages by before` (`adminLogModel.test.ts`); `pink gate is shown paused with no control`, `disabled governance hides the page` (`governanceModel.test.ts`) | AC03, AC06 |
| R09 | `p13_admin_settings.rs`: remote admin may switch learned memory; context and write grants may not (403 `forbidden`); refused over the generic REST route as over MCP (T7); an audit row with keys only. `p13_admin_log.rs`: rows of project A never appear for project B; `ax_logs` rows are not in the admin log and admin rows are not in `ax_logs`; a refused admin call leaves a `denied` row. `p13_governance.rs`: REST and MCP answers are equal; no write path exists. `p13_learned_list.rs`: a non-admin reader pages records and gets `prohibited` while off. `ax-admin/tests/learned_memory.rs`: the admin proxy passes a context key's refusal through unchanged; disabled state before switching on and enabled after, end to end through ax-admin. `ax-cli/tests/p13_admin_cli.rs`: `ax admin log --json`, `ax admin governance --json`, `ax learned-memory list --json`, exit codes. `e2e/learnedMemory.spec.ts` (written, run per owner question 7): switch on in Settings, pages appear, a record with lineage, cancel a job, admin log shows the switch, roles and labels on every control | AC01–AC07 end to end |

## Acceptance mapping

| ID | P13 criterion | Plan |
|---|---|---|
| P13-AC01 | Feature-specific sections controlled by settings | Decisions 1 and 8 (module `learnedMemory`); R02, R05, R06, R07, R09 |
| P13-AC02 | Admin actions authorised | Server checks unchanged and extended (decisions 1, 2, 5); UI disables without the grant (decision 8); R09 refusal equivalence across MCP, REST and the admin proxy |
| P13-AC03 | Log view shows AX administrative actions rather than unrelated operational noise | Decisions 5 and 9; R04, R08, R09 (both directions of separation, per-project isolation) |
| P13-AC04 | Learned claims distinct from verified evidence | Decision 8 labels; R06 tests. No learned model output exists under OD-26; derived records and generated dataset answers are the claims shown |
| P13-AC05 | Architecture reflects actual enabled features | Decision 8 components panel from discovery and module status; R06 |
| P13-AC06 | Pink Gate remains paused | Decision 6 (constant from code, no control, warning on mismatch); R04, R08 |
| P13-AC07 | No misleading enabled feature when deferred | Decision 3 (`DEFERRED_SECTIONS`), deferred rows only on Overview, no pages for them; R01, R03, R06 |

Step-level criteria that need a learned model (P13.D scheduler, P13.E approval/activation/rollback and comparison, P13.F learned routing and benchmarks) are recorded DEFERRED (OD-26), not PASS.

## Risks

1. **No build until the end (OD-33).** Compile errors, lints and TypeScript errors from four Rust rounds and four UI rounds surface only in the combined build. Mitigations:
   - R01 fixes every shared name first;
   - every round lists the exact signatures it calls;
   - R10 checks call sites against definitions by reading.
2. **P12 is not closed.** The OD-32 boundary build is not recorded as finished in `execution/state.json`. A P12 fix in `tools.rs`, `capabilities.rs`, `remote/server.rs` or the registry can conflict with P13. R01 starts from the P12 head after its boundary result, or rebases onto it, and R10 re-reads the touched areas.
3. **Remote writes to the machine file.** AX Admin changes `~/.ax/config.json` on the server machine. Mitigations:
   - only boolean switches are writable;
   - argv, paths, base models and external flags stay file-only (decision 1);
   - writes are audited (decision 5).
4. **The gate coupling.** Switching learned memory on also switches on recall routing (owner question 2). The settings text must say so, or a person enables routing without meaning to.
5. **Audit table scope.** `security_audit_log` is machine-global. A filter mistake leaks other projects' admin rows. R04 filters in SQL by project and R09 tests both directions. Rows keep names and ids only (T14).
6. **Shared hot files.** `tools.rs` (9,740 lines) and `remote/server.rs` (5,174 lines) are each owned by one round in a wave. The UI shared files are confined to R05.
7. **Web UI not covered by cargo.** With `AX_SKIP_WEB_BUILD=1` the TypeScript is never compiled by the Rust build. Without owner question 7's npm step, the UI rounds stay unverified. P02-I-F009 already fails `typecheck` and must be told apart from new errors.
8. **Old-server compatibility.** An older Ax without `ax_admin`, `list` or `status.modules.learnedMemory` must show fewer pages, not errors. This follows the existing rule that a page shows only when its tool is listed (`pages.ts` header), with R06–R08 model tests for missing fields.
9. **Scope creep into P14.** Per-user ACLs for derived records are P14.A. P13 shows only what the existing `KnowledgeCaller` visibility allows and counts the rest as hidden.

## Audit plan (end of phase; no boundary build now, OD-33)

P13-R10 runs read-only at one recorded commit after R09 is integrated. Auditors write only their audit records under `execution/audits/`.

1. **Integration auditor.**
   - Every new action and capability is in the registry.
   - MCP schema, CLI clap and REST generic route agree, with stated exceptions (the local MCP exception of `ax_admin`).
   - Discovery shows `deferredSections`.
   - Generated instructions name `list`, `instructions`, `repair` and `ax_admin`, and no deferred operation.
   - The admin pages call only tools and actions that exist.
2. **Security auditor.**
   - Admin grant checks on every new write and on `ax_admin`, the same over MCP, REST and the admin proxy (T7).
   - The origin check on learned switches.
   - No argv or path writable remotely.
   - Audit rows without arguments or values.
   - Per-project log isolation.
   - The governance path stays inside the project with a size cap.
   - No new learned output reaches policy (T16).
3. **Architecture auditor.**
   - No write in `crates/ax-web`, `crates/ax-desktop-client` or `.github/workflows` (`git diff --stat` of the phase).
   - ax-admin keeps its two runtime dependencies (`crates/ax-admin/tests/isolation.rs` still holds).
   - No new subsystem duplicates `ax_settings`, `ax_seeding`, `ax_capabilities` or the audit table.
   - Slim ax gains no ML or Python dependency.
4. **Regression reviewer.**
   - `ax_settings get`, `ax_seeding` and `ax_learned_memory` answers are additive.
   - Existing orchestration rows are unchanged.
   - The Call log is unchanged.
   - Every page of an older server still renders.
   - The `tools/list` ceiling is unchanged (`ax_admin` is unlisted).
5. **Specification validator (L5 under OD-03).**
   - PASS, FAIL, BLOCKED or NOT_APPLICABLE per P13-AC01–AC07 and per step A–H, with the OD-26 deferrals marked DEFERRED.
   - Check that no deferred feature is presented as enabled.
   - Check that Pink Gate has no code path to any state but PAUSED.
6. **Static checks without a build.**
   - Signatures called against signatures defined, for every cross-crate call added in R02–R04 and R09.
   - Every new test file is registered: `package.json` test list, `#[cfg(test)]` modules, and cargo test target discovery by file location.
   - Every new web-ui import resolves to an existing export.

A FAIL opens a corrective phase P13-C01 with a budget recorded before delegation (§1.5). The phase status then becomes "implemented, audited, not built" (OD-33). VERIFIED waits for the combined P13–P15 boundary build and its evidence.
