# EVIDENCE-08: structured agent editor

Spec: [SPEC-08.md](SPEC-08.md) · Plan: [PLAN-08.md](PLAN-08.md)

Status: **built and reviewed.** The review loop closed with a round of zero findings on both sides (server round 8, admin round 7). The gate numbers below come from one fresh run on commit `5d1edc81` after the loop closed. Not production-ready: see *Open* at the end.

## Slices

| Slice | Commit | Content |
|---|---|---|
| 08-A preview, validate, context options, matching off | `2e26f126` | `agentPreview`, `agentValidate`, `contextOptions`; `context.matching` default off; `ax_policy_manage` version/create/basedOn; CLI `ax agent preview/validate/context-options`. Not RED first: agentPreview, agentValidate and contextOptions were written with their tests in the same step (named here, not hidden). |
| 08-B clone, restore, templates newId, run vendor, readiness | `6fc05203` | RED evidence for every new action and flag. |
| 08-C editor model and sections | `92a3d4cf`, `b82e2a59` | agentDraft property tests (300 frontmatters, 3000 mutated JSON texts); scenarios 1, U6, 7, U1, 8. |
| 08-D pickers, preview, enforcement, vendor readiness | `fe9ea85b` | Scenarios 2, 4, 5. |
| 08-E templates, duplicate, history | `1afba33c`, `c0752d2a` | Scenarios 6, 11. |
| 08-F run dialog, stories, widths | `93b2d50a`, `96566911` | Scenarios 9, 10, 12; 390/768/1280 px with axe. |
| Review fixes | `1cd58d51` … `5d1edc81` | Every fix with a test seen failing first, except where named under *Review rounds*. |

## Requirements and their evidence

| Row | Evidence (fresh run on `5d1edc81`) | Ticked |
|---|---|---|
| AOO-08-01 Sectioned editor | Unit: `agentDraft.test.ts` "the sections are the ones SPEC-08 U2 names, and each edits its own keys", "every known key belongs to one section…". Story: "08 scenario 1: each section of the agent editor edits its fields, saves, and shows them when opened again". Scheduling opens the existing schedule editor (C2): stories "review 08-4: the Scheduling section edits a schedule and adds one…", "review 08-5: an open schedule form is not dropped…". | yes |
| AOO-08-02 Context selection | Backend: `run_context.rs` `the_preview_returns_the_context_the_run_sealed`, `with_matching_off_a_run_gets_only_what_the_agent_names`, `an_empty_task_still_gets_the_named_context_when_matching_is_off`; `agent_editor_actions.rs` `context_options_list_what_an_agent_can_select`. Unit: `agentEditorModel.test.ts` search/filter and inheritance tests. Story: "08 scenario 2: the pickers search and filter, save exactly the chosen items, and the preview shows them". Nothing is injected by default: `context.matching` off (Q8-2). | yes |
| AOO-08-03 Vendor and model from readiness | As approved in SPEC-08 U5 (Q8-4): installed, runnable here, matrix state *not verified*, authentication *not checked*; no authentication probe and no model catalog. Unit: "readiness says what keeps a vendor from running, and only runnable vendors can be chosen". Backend: `vendors_report_readiness_without_an_authentication_probe`. Story: "08 scenario 4: the vendor choice shows readiness, and a vendor not runnable here is said so". | yes, as narrowed by U5 |
| AOO-08-04 Permissions and execution | Unit: `agentDraft.test.ts` "a new agent starts with the restrictive defaults"; `agentEditorModel.test.ts` "a control says whether the runtime enforces it, and a claim is named as one". Backend: `a_preview_names_the_unenforced_controls_a_run_would_be_refused_on`. Stories: "08 U6: a new agent starts with approval, a timeout, 20 turns, read-only files, no network, git and deploy off", "08 scenario 5: on claude a network allowlist cannot be enforced and the tool lists are claimed, not verified". | yes |
| AOO-08-05 Templates | Story: "08 scenario 6: templates are searched and previewed, installed under a new id or customized, and an agent is duplicated". Backend: `a_template_is_installed_under_a_new_id`, `clone_copies_an_agent_to_a_new_disabled_one`, `a_clone_keeps_the_keys_the_orchestrator_does_not_know`. | yes |
| AOO-08-06 JSON and YAML source | Property: `agentDraft.test.ts` "source and back returns the same frontmatter, unknown keys and their order kept" (300 generated frontmatters) and "the JSON scanner accepts exactly what JSON.parse accepts" (3000 mutated texts). Story: "08 scenario 7: source mode keeps an unknown key, a parse error names its line, and an unknown key in permissions is refused by name". | yes |
| AOO-08-07 Optimistic concurrency | Backend: `policy_agent_editor.rs` `get_reads_the_version_and_create_and_based_on_are_checked`, `create_is_refused_for_an_agent_not_yet_migrated`, `create_on_the_id_of_an_unreadable_agent_is_exists`; `agent_editor_actions.rs` `restore_writes_an_earlier_version_and_checks_based_on`, `concurrent_copies_to_one_id_are_refused_with_exists`; `one_registry.rs` `a_stale_restore_of_equal_content_is_a_conflict`. Unit: "a save sends the frontmatter and body with create or basedOn". Stories: "08 scenario 8: a save over a newer version offers reload and compare, and keeping the draft saves it", "08 scenario 11: … a stale restore is a conflict". | yes |
| AOO-08-08 Run dialog | Unit: `runDialogModel.test.ts` (7 tests: vendor choice, refused controls, Start gated on validation and preview, runStart arguments, run state, limit source, vendor-read states). Backend: `run_start_takes_a_vendor_and_accept_unenforced`, `the_preview_limits_are_the_ones_a_run_gets`, `an_acceptance_that_cannot_be_audited_cancels_its_run`. Story: "08 scenario 9: the run dialog previews the prompt, refuses Start on a validation error, and the started run is queued and completes" (stand-in runtime). | yes |

## Deviations and notes

- The editor is a drawer opened from the Definition tab, not its own route.
- Scenario 9's validation refusal is mocked in the browser (`page.route`); the started run uses the stand-in runtime the e2e harness puts on PATH.
- Scenario 10: no non-operator key can save agents, so the story shows the read-only page for a context key and the server's widening refusal for the admin. Remotely `ax_policy_manage` needs the project admin grant; a grant change through it is checked and audited as that credential (review 08-6).
- A frontmatter key that is a whole number is ordered first (JavaScript object key order); its value is kept.
- No CHANGELOG file exists; the `context.matching` behaviour change is named in the guide and README.
- The version race of `get_agent_versioned` (review 08-2) could not be made deterministic as a RED test; it is fixed by construction (the version is read under the policy write lock).
- A new agent whose draft was already edited when the machine cost cap arrives does not get the cap filled in (it is never set over a draft); the guide says so.
- A project agent's policy file does not keep where a clone came from; the clone answer names it (`clonedFrom`).
- The "active" label in the Scheduling list counts an enabled schedule as active, as the Schedules page does (pre-existing; not phase 08).
- On the Schedules pages the schedule card's Close drops typed text without asking (pre-existing; not phase 08).

## Review rounds

Each round was a fresh reviewer that had not seen the code before. Fixes were made with a test seen failing first.

| Round | Server findings | Admin findings |
|---|---|---|
| 1 | 7 | 8 |
| 2 | 8 | 7 |
| 3 | 4 | 6 |
| 4 | 4 | 5 |
| 5 | 5 | 6 |
| 6 | 4 (one only partly real: a client key cannot reach `ax_policy_manage`; the audit actor was real) | 2 |
| 7 | 1 | 0 real (one claim not reproducible: the Agents page buttons do not disappear while a modal is open, so a dialog's opener cannot vanish with no dialog left; no code changed without a RED test) |
| 8 | 0 | — |

Not RED first, named: the review 08-6 grant-audit fix was written before its test; the test was then shown failing on the code without the fix (actor `policy`). The review 08-5 tool-gate fix (`schedulingState`) cannot be reached in the running app; its RED is a missing export.

## Gates (fresh run on `5d1edc81`)

| Gate | Result |
|---|---|
| `cargo fmt --all --check` | clean |
| clippy `-p ax-orchestrator -p ax-mcp -p ax-policy --no-deps --all-targets -D warnings` | clean |
| `cargo test -p ax-orchestrator -p ax-mcp -p ax-policy` | 1278 passed, 1 failed: the known root-only `ax-policy agents::tests::a_policy_file_that_cannot_be_removed_is_named` |
| `cargo test -p ax-cli --test orchestration_parity` | 5 passed |
| web-ui `npm test` | 511 passed |
| web-ui `npm run typecheck`, `npx vite build` | clean |
| e2e `orchestration-views.spec.ts -g '08 \|review 08'` (seeded) | 45 passed, with the 390/768/1280 px and axe stories; the screenshots in `evidence/08` are from this run |
| e2e `orchestration.spec.ts` | 29 passed |
| e2e `modules.spec.ts` | 3 passed |
| e2e `admin.spec.ts` | Serial file. Run 1 stopped at the known flaky "F1-F3" (the palette chose another result; 7 passed before it). Run 2 passed F1-F3 and stopped at the known flaky "nested plans" (8 passed). Run 3, with the four known flaky stories excluded: 24 passed. "focus lap: a light" and "access: an admin adds" did not run to a pass in this run; none of the four is a phase 08 story. |

## Open

- No model catalog and no authentication probe (Q8-4, by decision).
- The known root-only failure `ax-policy agents::tests::a_policy_file_that_cannot_be_removed_is_named` (this container runs as root; a read-only file is removable by root).
- Flaky admin.spec stories, not touched by phase 08 (see the gate table).
- The ax-cli `server_http.rs` clippy error (outside the gated crates) and the phase 07 open items stay open.
- Not production-ready.
