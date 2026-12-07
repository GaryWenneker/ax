# P08-R06 independent specification validation

Validator: an independent spec-validator agent with read-only access (L5 under OD-03). Scope: P08-R01..R05 at `b3fe72ae`, judged against SPEC P08 (§5.3, §6.1, §6.2, §7), SPEC-AMENDMENTS, OD-26, plans/P08-plan.md and the round records P08-R01..R05. Nothing was built, run or compiled.

**Verdict: PASS** (VERIFIED P0 0, P1 0, P2 0, P3 3; SUSPECTED P3 1; P4 6, P5 4)

## Plan decisions

| # | Verdict |
|---|---|
| 1 slim crate, gating, machine-only | MET |
| 2 runtime contract | MET |
| 3 hardware discovery | MET |
| 4 base model descriptors | MET |
| 5 jobs | MET (note F11) |
| 6 limits | MET |
| 7 packaging, draft only | MET |
| 8 evaluation and feasibility | MET (plan scope) |
| 9 surfaces | MET, with accepted deviations |

## Acceptance criteria

| Criterion | Verdict |
|---|---|
| One optional local end-to-end pipeline | MET, with the stub trainer only (OD-26 deviation) |
| Safe cancellation and resource enforcement | MET |
| No mandatory core runtime dependency | MET |
| Reproducible comparative evaluation | PARTIAL / DEFERRED-BY-OD-26 |
| Feasibility decision recorded independently | MET (`not_measured`) |
| No production model activation | MET |

## Findings

| id | sev | status | statement | fix |
|---|---|---|---|---|
| P08-SV-F01 | P3 | VERIFIED | The P08.D deviations from research MeMo are not documented anywhere. | Add a "Differences from research MeMo" docs subsection. |
| P08-SV-F02 | P3 | VERIFIED | `train_status` and `feasibility` show job and evaluation metadata for every dataset to any project reader (`service.rs:415-428`, `937-945`). This is T1, metadata only. | Filter to the caller's `dataset_list`, or document it until P14. |
| P08-SV-F03 | P3 | VERIFIED | Artifact formats are not verified (`protocol.rs:553-559`, `package.rs:206-212`), although P08.A requires it. | Allow-list the formats and refuse others as `packaging_failed`. |
| P08-SV-F04 | P3 | SUSPECTED | P08.H asks for graph and hybrid baselines; only memory recall is measured. | Record these baselines as outstanding in the feasibility reason or the docs. |
| P08-SV-F05 | P4 | VERIFIED | The seeded sections mention training unconditionally. | Gate the text, or amend the plan. |
| P08-SV-F06 | P4 | VERIFIED | Held-out is withheld at the protocol level only; sibling partitions can be read from disk. | Stage the train and validation items into the job directory. |
| P08-SV-F07 | P4 | VERIFIED | A crash between spawn and `set_pid` leaves an orphan that recovery cannot kill. | Record the pid at spawn. |
| P08-SV-F08 | P4 | VERIFIED | Cost is not recorded on the error path, and short runs report about zero CPU. | Take a final sample at exit and record cost on errors. |
| P08-SV-F09 | P4 | VERIFIED | Limits are best effort: a 2 s poll, a group that `setsid` escapes, and memory measured on Linux only. | Document the limitation. |
| P08-SV-F10 | P4 | VERIFIED | The base model revision is attested by config only; the weights are not hashed. | Add an optional content hash to the descriptor. |
| P08-SV-F11 | P5 | VERIFIED | Pre-start revocation returns an error without creating a job record, and identical jobs are requeued or adopted. | None needed; documented. |
| P08-SV-F12 | P5 | VERIFIED | The §6.2 `runtime`, `method` and `auto_activate` keys do not exist (that section is a proposal only). | None. |
| P08-SV-F13 | P5 | VERIFIED | Extra dependencies (ax-db, ax-memory, serde_json, libc); the stub bin target lives in ax-training. | None (none is an ML dependency). |
| P08-SV-F14 | P5 | VERIFIED | The MCP test runs no real job and has no remote path-stripping test. | Add tests. |
