# P13-R10 independent specification validation

- **Validator:** an independent read-only spec-validator agent (L5 under OD-03).
- **Head:** `78013893`, rounds P13-R01 to R09.
- **Build:** nothing was compiled or run (OD-33).
- **Tools:** the validator had no shell, so it worked from reading and grep only. The orchestrator checked old ax with git; see the last section.

**Verdict: PASS.**
- VERIFIED: P0 0, P1 0, P2 0, P3 1, P4 3.
- SUSPECTED: P3 1, P4 3.

Every learned-model item is DEFERRED under OD-26, and no deferred item is shown as enabled. The phase status is "implemented, audited, not built" (OD-33).

**Coverage limits stated by the validator:**
- Read only partly or by grep:
  - `adminLogModel.ts`, `settingsModel.ts`, `seedingModel.ts` and their tests;
  - the page `.tsx` bodies;
  - `admin_cmd.rs`, `learned_memory.rs` and most of `capabilities_cmd.rs`;
  - the three docs;
  - `ax-capability/src/{lib,actions}.rs`;
  - round records R01–R08;
  - the bodies of the P13 integration tests and the e2e spec.
- `SPEC-AMENDMENTS.md` has no P13, Pink Gate, learned or admin entries (by grep).

## Steps

| Step | Verdict | Evidence |
|---|---|---|
| A Settings | MET (by reading) | The `learned` group has 19 rows (`settings_tool.rs:1418-1436`): machine switches at `:105-107`, project restrict-only rows at `:60-61` and `:1047-1056`, and 14 read-only rows at `:79-94`. `status.modules.learnedMemory` is built at `:393-440`. The origin check is at `:129-148` and `:479-491` (OD-35 q1). Seeding `instructions` and `repair` are at `tools.rs:4696-4757`, and `repair` counts as a write (`server.rs:2158-2161`). Tests: m6–m12, `seeding_*` and `p13_admin_settings.rs`. |
| B Overview | PARTIAL, as planned | `overviewOf` (`learnedMemoryModel.ts:137-207`). Model health, active model and learned latency are deferred (OD-26). |
| C Knowledge, datasets, provenance, conflicts | MET (by reading) | `list` is a read (`tools.rs:7034-7045`, `7532-7581`). `service::list_in` (`service.rs:790-836`) and `store.list_page` (`store.rs:1021-1063`) page by visible records, count hidden ones and strip the text of invalidated or quarantined records. The labels are "Derived (advisory)" and "Generated" (`learnedMemoryModel.ts:351-365`). |
| D Training | MET; the scheduler is DEFERRED (P11) | Start needs admin, an open gate and a plan that was not refused (`learnedMemoryModel.ts:797-804`, OD-35 q6). The e2e cancel test is `test.fixme`. |
| E Models | DEFERRED (OD-26, P09) | Read-only `not_measured` (`learnedMemory.tsx:871`). Deferred sections have no action, route or CLI word (`deferred.rs:271-307`, `:368`). |
| F Routing, benchmarks | PARTIAL; benchmarks and learned routing are DEFERRED (P15, P10) | A components panel row with the provider order (`learnedMemoryModel.ts:304-339`). Display of routing warnings was not verified. |
| G Governance, Pink Gate | MET | Pink Gate is a constant (`admin_tool.rs:380-388`). Differences only add warnings (`:617-649`). The UI re-derives PAUSED and has no control (`governanceModel.ts:40-65`, `113-123`). Path containment is at `admin_tool.rs:468-534`. |
| H Permissions, accessibility, isolation, e2e | PARTIAL | Accessibility is tested through roles and labels only (OD-35 q8). The e2e is NOT_RUN (OD-35 q7). |

## Acceptance criteria

| Criterion | Verdict | Evidence |
|---|---|---|
| AC01 sections follow settings | MET | `pages.ts:165-169`, `modulesModel.ts:56-60`, `Shell.tsx:164`, `settings_tool.rs:396`; `p13_learned_list.rs`, `ax-admin/tests/learned_memory.rs:291` |
| AC02 admin actions authorised | MET | `server.rs:2212-2214`, `2525-2539` and `2187-2208` (denied rows); `learnedMemoryModel.ts:760-813` |
| AC03 admin log, not noise | MET, narrowed (SV-F04) | `access.rs:1414`, `1487-1516`; `admin_tool.rs:290-371`; `p13_admin_log.rs`, `p13_admin_cli.rs` |
| AC04 learned claims distinct | MET (by reading) | `learnedMemoryModel.ts:351-365`, `395` |
| AC05 architecture reflects features | MET | `learnedMemoryModel.ts:304-339`; `mcp.rs:37`, `526-529`; `discovery_goes_through_the_proxy_for_a_reader` |
| AC06 Pink Gate paused | MET | Constant only; five tests across `admin_tool.rs`, `p13_governance.rs` and the CLI |
| AC07 nothing deferred shown as enabled | MET | `deferred.rs:271-307`; `capabilities.rs:1020-1029`, `1242`; `learnedMemoryModel.ts:245-254` |

No test could be confirmed for:
- A: "show real capabilities and disabled states" (the tests exist by name but were not read);
- B: provider availability;
- F: routing inspection;
- H: accessibility (covered only by the e2e, which does not run).

## Deviations

None from OD-26, OD-33 or OD-35.

## Findings

| id | sev | status | statement | fix |
|---|---|---|---|---|
| SV-F01 | P3 | VERIFIED | `ax_seeding repair` ignores `dryRun`. `tools.rs:4696-4700` writes, while `write_entry` (`admin_tool.rs:325-327`) logs the call as a dry run. Only direct MCP and REST callers are affected. | Treat `repair` with `dryRun` as `instructions`, or refuse it, and never log a call that wrote as a dry run |
| SV-F02 | P4 | VERIFIED | `admin_audit` swallows failures (`server.rs:1294-1311`), so the admin log can be incomplete without anyone noticing | Report the failure in the answer or in the server log |
| SV-F03 | P4 | VERIFIED | The cancel flow has no passing test: the e2e is `test.fixme`, and there is no stand-in trainer | Add a stand-in trainer test |
| SV-F04 | P4 | VERIFIED | The admin log reads only four subject types (`access.rs:1414`), which is narrower than the spec wording "AX administrative actions". This follows plan decision 5 and OD-35 q4 literally | Document the scope, or widen the list on request |
| SV-F05 | P3 | SUSPECTED | `get` shows `trainer.command`, `trainer.workingDir` and the base models to a remote admin (`settings_tool.rs:1059-1075`). A trainer argv may hold paths or credentials (T14) | Remotely, show only whether each is set, or confirm that the values are redacted |
| SV-F06 | P4 | SUSPECTED | `ax-admin/build.rs:24-26` still has a stale rebuild trigger on `../ax-web/web-ui`. The plan leaves it alone | None needed |
| SV-F07 | P4 | SUSPECTED | Not verified that the `training_eligible` count and `list` are purely additive, for `StoreSummary` consumers and the OpenAPI GET enum order | Regression audit to confirm |
| SV-F08 | P4 | SUSPECTED | Not verified that the seeded instructions (now v3) name `list`, `instructions`, `repair` and `ax_admin`, and no deferred operation | Integration audit to confirm |

## crates/ax-web and crates/ax-desktop-client (checked by the orchestrator with git)

- No commit in `51b71204..HEAD` other than the main merge touches either crate (checked with `git diff-tree` per commit).
- `git diff --stat 78a25916 HEAD -- crates/ax-web crates/ax-desktop-client` is empty. Both crates on the branch are identical to main.
