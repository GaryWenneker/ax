# Owner decisions

Recorded by the orchestrator from the owner's answers in this session (2026-12-06T09:33:12Z). These are the owner's choices from offered options, quoted as selected.

| ID | Question | Owner's answer | Effect |
|---|---|---|---|
| OD-01 | How to treat `origin/feat/ax-intelligence` (ADR-000) | "Merge first, build on it" | ADR-000 ACCEPTED, option 1. The branch is integrated into the writing branch with the reconciliation of P01-F703 before P02 starts. Merging into `main` remains a separate step under repository policy. |
| OD-02 | P01 baselines need a build | "Build here, this once" | `slim-ax-only` build rule lifted for this one P01 baseline measurement only, in the cloud container. Environment recorded; build output deleted afterwards. Not a precedent for later builds. |
| OD-03 | Same-model audits (L5) | "Accept same-model audits" | Owner exception for L5: a same-model, separate-context audit counts as independent validation for VERIFIED. |
| OD-04 | 11 ADRs and 8 spec amendments | "Approve all" | ADR-000…ADR-010 ACCEPTED. Amendments A1–A8 approved as spec revision 1.1 ([SPEC-AMENDMENTS.md](SPEC-AMENDMENTS.md)); `SPEC.md` (rev 1.0) stays as received. |
| OD-05 | P02-I boundary build | "Yes, build here once" | One run of the P02-I boundary check set in the cloud container at the frozen candidate; output deleted afterwards. Not a precedent. |
| OD-06 | P02-I-C01 recheck build | "Yes, build here once" | One run of the narrow recheck (clippy -D warnings with intelligence, ax-mcp/ax-cli intelligence tests, slim check with intelligence; no default-feature check, so old ax is not built) at candidate `0f1550c1`; output deleted afterwards. Not a precedent. |
| OD-07 | P02 boundary build | "Yes, build here once" | One run of the P02 boundary check set (fmt; clippy -D warnings with and without intelligence; ax-memory, ax-remote-client, ax-mcp, ax-cli tests; slim check; no default-feature check) at candidate `7118cf1d`; output deleted afterwards. Not a precedent. |
| OD-08 | P02-C02 recheck build | "Yes, recheck once" | One incremental run of the ax-memory and ax-remote-client tests (root-only folder test skipped) plus ax-memory clippy at `6042d86c`; output deleted afterwards. Not a precedent. |
| OD-09 | P03 boundary build | "Yes, build here once" | One run of the P03 boundary check set (fmt; clippy -D warnings with and without intelligence; ax-capability, ax-policy, ax-installer, ax-memory, ax-mcp, ax-cli tests; slim checks; default-feature check with AX_SKIP_WEB_BUILD=1) at candidate `f4be0b18`+record; output deleted afterwards. Not a precedent. |

## OD-10 (2026-12-06): P03-C02 recheck build

One recheck build of the full P03 boundary set at `b340c0e0`, building incrementally on the output of the OD-09 run. All build output is deleted afterwards. The approval covers this run only.

## OD-11 (2026-12-06): P03-C03 small recheck

One recheck at `781e6d8c`: clippy with and without intelligence, plus the ax-policy and ax-installer tests, built incrementally on the existing output. All build output is deleted afterwards. The approval covers this run only.

## OD-12 (2026-12-06): P03-C04 recheck

One recheck at `aaf9f922`: clippy with and without intelligence, plus the ax-policy and ax-installer tests, built incrementally on the existing output. All build output is deleted afterwards. The approval covers this run only.

## OD-13 (2026-12-06): P03-C05 clippy recheck

One clippy run of each feature set (with and without intelligence) at `04aaa737`, built incrementally on the existing output. All build output is deleted afterwards. The approval covers this run only.

## OD-14 (2026-12-06): remote offline upload scope (threat T12)

The resilient-memory spec section 5.3 stays as it is: a write grant (OAuth `memory:write`) may call remote `ax_offline` `status` and `import`. P04-R03 had made these admin-only; that change was reverted. The T12 control is the import-time permission re-check from P04-R03: a refused event gets the receipt `Unauthorized` and is never applied.

## OD-15 (2026-12-06): P04 transports configuration scope

The P04-R05 audit (F02) found that the `transports` configuration and the resolver have no production effect. P04-C01 makes the configuration take effect where ax itself acts:
- The offline queue (`Spool::publish`) and import refuse when the offline transport is forbidden.
- Preflight and `ax status` report the forbidden and unavailable transports.
- Seeded instructions tell agents to honour them.

Automatic client-side fallback through the resolver stays with P12.

## OD-16 (2026-12-06): P04 boundary build

One build of the full P04 boundary set at `d61348d7`: fmt, clippy with and without intelligence, the tests of the touched crates, the slim checks and the default check. All build output is deleted afterwards. The approval covers this run only.

## OD-17 (2026-12-06): P04-C02 recheck and the tools/list ceiling

One recheck at `2e992017`, building incrementally on the OD-16 output: clippy with and without intelligence, plus the ax-offline, ax-mcp and ax-cli tests. The default `tools/list` ceiling is raised from 24,000 to 24,500 characters for the P04 parameters. All build output is deleted afterwards. The approval covers this run only.

## OD-18 (2026-12-06): a broken project ax.json fails closed for transports

Answer to P05-R06-F08. When the project's `ax.json` cannot be parsed, its transport restrictions are not dropped. Every transport except the CLI is forbidden, with a warning naming the file, until the file is fixed. The offline settings read a broken project file the same way. A broken machine file still forbids every transport. This replaces the P04-C01-F03 fallback to the machine settings.

## OD-19 (2026-12-07): P05 boundary build

One build of the full P05 boundary set at `1bedbc4e`: fmt, clippy with and without intelligence (`--keep-going`, all targets), the tests of ax-policy, ax-installer, ax-offline, ax-memory, ax-usage, ax-mcp and ax-cli, the slim checks and the default check with `AX_SKIP_WEB_BUILD=1`, in an isolated HOME and skipping the three root-only tests. All build output is deleted afterwards. The approval covers this run only.

## OD-20 (2026-12-07): P05-C03 recheck

One recheck at `ed188af7`: clippy with and without intelligence (`--keep-going`, all targets) on ax-policy, ax-installer, ax-offline, ax-memory, ax-usage, ax-mcp and ax-cli, plus the tests of ax-policy, ax-mcp and ax-cli. It runs in an isolated HOME and skips the root-only tests. All build output is deleted afterwards. The approval covers this run only.

## OD-21 (2026-12-07): P06 boundary build

One build of the full P06 boundary set at `7b77972b`. It runs fmt, clippy with and without intelligence (`--keep-going`, all targets) on ax-knowledge, ax-memory, ax-usage, ax-offline, ax-capability, ax-policy, ax-installer, ax-mcp and ax-cli, the tests of those crates, the slim checks, and the default check with `AX_SKIP_WEB_BUILD=1`. It uses an isolated HOME and skips the three root-only tests. All build output is deleted afterwards. The approval covers this run only.

## OD-22 (2026-12-07): P06-C03 compile-check loop

The P06 boundary build stopped at the first compile error in the new `ax-knowledge` crate. For P06-C03 only, the owner allows repeated `cargo check` and `cargo clippy` runs, without tests, on ax-knowledge and the crates that depend on it, while compile errors and lints are fixed. These runs reuse the OD-21 build output. One full recheck with tests follows at the end. All build output is deleted afterwards.

## OD-23 (2026-12-07): P06-C03 rerun of two test targets

The P06-C03 full recheck at `8957af00` filled the session disk. Four tests in two targets failed: `ax-cli` `daemon_lifecycle` with `No space left on device`, and one in `ax-mcp` `remote_intelligence`. The owner allowed one rerun of just those two targets, reusing the build output, once the incremental cache had been removed. All build output is deleted afterwards.

## OD-24 (2026-12-07): P07 boundary build with a check loop

One build of the P07 boundary set at `c6dd7e48`: fmt, clippy with and without intelligence (`--keep-going`, all targets) on ax-knowledge, ax-policy, ax-capability, ax-mcp and ax-cli, the tests of those crates, the slim checks and the default check. It runs with `AX_SKIP_WEB_BUILD=1` and `CARGO_INCREMENTAL=0` in an isolated HOME, and skips the root-only tests. If it hits compile errors or lints, repeated `cargo check`/`cargo clippy` runs without tests are allowed on ax-knowledge and its dependents while they are fixed, as OD-22 allowed for P06. `p07_golden` may be run once to fill in the fixed test values. One full recheck with tests follows. All build output is deleted afterwards.

## OD-25 (2026-12-07): P07-C03 rerun of the ax-knowledge library tests

The P07 recheck at `17b96ead` failed two `reflection::validate` unit tests whose expected reasons predated the C01-A leak-first check order. The owner allowed one rerun of `cargo test -p ax-knowledge --lib` at `e00a137f`, after the test-only fix, reusing the build output. All build output is deleted afterwards.

## OD-26 (2026-12-07): P08 plumbing now, feasibility gate deferred

The execution container has 4 CPUs, 15 GB RAM, no GPU and no ML stack, so real training and evaluation (P08.C, D, H) cannot run here.

P08 builds its model-free parts:
- the training runtime contract outside the Rust core (P08.A);
- hardware discovery with explicit unsupported states (P08.B);
- the job lifecycle, cancellation and checkpoints (P08.E);
- resource and cost limits, with external training denied by default (P08.F);
- adapter packaging metadata with no automatic activation (P08.G);
- a stub trainer for tests only.

The prototype feasibility gate is recorded as **not measured (no capable hardware)**. Under the spec this defers P09–P11 and the Learned Memory parts of P12–P14. Work continues with the parts of P12, P13 and P14 that do not depend on Learned Memory, and with the P15 baseline. No model is downloaded, trained or activated.

## OD-27 (2026-12-07): the training job store stays separate until P11.A

P08-R06 F13 found that `ax-training` adds a third job system beside ax-orchestrator and ax-intelligence. The owner decided to keep the separate store (`jobs.db`) for P08 and to merge or reuse an existing job system when P11.A (production training) is built.

## OD-28 (2026-12-07): P08 boundary build with a check loop

One build of the P08 boundary set at the head after P08-C02:
- fmt;
- clippy with and without intelligence (`--keep-going`, all targets) on ax-training, ax-knowledge, ax-policy, ax-capability, ax-mcp and ax-cli;
- the tests of those crates;
- the slim checks and the default check.

It runs with `AX_SKIP_WEB_BUILD=1` and `CARGO_INCREMENTAL=0` in an isolated HOME, and skips the root-only tests. Compile, lint and test failures in P08 code may be fixed with repeated check, clippy and targeted test runs on ax-training and its dependents, followed by one full recheck. All build output is deleted afterwards.

The owner did not answer whether the seeded instructions should mention training only when it is enabled (P08-SV-F05). The code stays unchanged, and the question stays open.

## OD-29 (2026-12-07): P08-SV-F05 and the P08-C04 check

The owner had skipped the SV-F05 question by mistake and asked for the item to be done. P08-C04 follows the P08 plan: the seeded instructions mention training only when training is enabled. The owner then allowed one targeted check with a fix loop:
- fmt;
- clippy, plain and with intelligence, on ax-policy, ax-installer and ax-cli;
- the tests of ax-policy and ax-installer;
- the ax-cli `--bin ax` and `p05_selective_seeding` targets.

All build output is deleted afterwards. This closes the open question recorded in OD-28.

## OD-30 (2026-12-07): P12 plan questions

1. The generic REST route also serves the existing P06–P08 `ax_learned_memory` actions, which involve no model. `LEARNED_MEMORY_REST_EXCEPTION` is retired.
2. P12.E is built now. The non-learned provider executor is wired into recall and preflight. Routing is opt-in and off by default, and the output is byte-identical while it is off. The learned provider is never routed.
3. P12 uses the host's configured project id. The verified mapping between replication id and checkout (ADR-008) stays in P14.D/F.
4. Discovery reports the resolved transport order, and agents switch transports themselves. Automatic fallback in ax's own CLI stays out of P12.

## OD-31 (2026-12-08): the remote host enforces a project's transports setting

P12-R07 F13 found that a project's `transports` setting could forbid REST and discovery would report REST as `prohibited`, yet the host still served it. The owner decided that the host enforces the setting. For a project whose transports forbid REST, the generic REST route, the capabilities route and the per-tool REST paths answer 403 `prohibited`. Discovery and behaviour agree.

## OD-32 (2026-12-08): P12 boundary build with a check loop

One build of the P12 boundary set at the head after the P12-C01 re-audit:
- fmt;
- clippy `-D warnings` with and without intelligence on ax-capability, ax-offline, ax-memory, ax-policy, ax-knowledge, ax-training, ax-installer, ax-mcp and ax-cli;
- the tests of those crates;
- the slim and default checks;
- one `tools/ax_agent_e2e.py` run on the debug binary.

It runs with `AX_SKIP_WEB_BUILD=1` and `CARGO_INCREMENTAL=0` in an isolated HOME, and skips the root-only tests. Compile, lint and test failures in P12 code may be fixed with repeated targeted runs. The `docs/PARITY.md` golden may be regenerated once with `AX_UPDATE_GOLDEN=1`. One full recheck follows. All build output is deleted afterwards.

## OD-33 (2026-12-08): build once at the end of P13–P15

The P12 boundary build under OD-32 is finished first. After that, P13, P14 and the P15 baseline are planned, implemented and audited by reading only, without builds. Their phase status stays "implemented, audited, not built" and none of them counts as VERIFIED yet. At the end, one combined boundary build of all three phases runs with a check loop, after one yes from the owner. The build covers fmt, clippy both ways, the tests, the slim and default checks and one `tools/ax_agent_e2e.py` run. The check loop then fixes failures with targeted runs and ends with one full recheck. All build output is deleted afterwards. The phases become VERIFIED only on that build's evidence. The owner accepted the risk that errors pile up across phases and surface only at the end.

## OD-34 (2026-12-08): free disk space before every build

Every build first makes sure there is enough free disk space. At the start of a build, at least 45 GB must be free. Before each build step, at least 30 GB must be free. If there is too little, stale test binaries and examples in that build's own target directory are deleted first. If there is still too little, the build does not start, and the shortfall is reported. Test binaries are deleted after each test step; the logs are kept. The rule came from the P12 boundary run, where the disk filled up and three daemon lifecycle tests failed with `No space left on device`. It applies to every later build, including the combined build under OD-33.

## OD-35 (2026-12-08): P13 plan questions

The owner took every recommendation in `plans/P13-plan.md`:
1. Only the `ax` CLI and AX Admin (the remote admin grant) may switch learned memory and training on or off. The local stdio MCP server and agent runs are refused.
2. `memoryProviders.enabled` still turns on recall routing too. The admin shows it as two rows and explains the effect.
3. The admin log and governance view are read through a new read-only `ax_admin` capability with the actions `log` and `governance`: on remote MCP, as `ax admin` on the CLI, and on REST through the generic route.
4. Audit rows are written for `ax_settings set` (keys only), `ax_seeding` writes, the six admin actions of `ax_learned_memory`, and refusals. Values and arguments are never stored.
5. The governance view is opt-in through `ax.json` `governance.stateFile`, and Pink Gate is shown as a constant PAUSED from code. This repository's `ax.json` stays unchanged in P13.
6. AX Admin may start a training job only while the training gate is open, after a dry-run plan. Otherwise the button is disabled and shows the reason. Cancel is always offered.
7. The combined OD-33 build also runs the ax-admin and ax-global-db tests and the web UI's `npm ci && npm run typecheck && npm test`. The 10 known typecheck errors (P02-I-F009) count as the baseline. The Playwright spec is written but not run, and is recorded as NOT_RUN.
8. Accessibility is covered by role and label assertions plus a static checklist in the audit, with no new dependency.
9. Deferred sections are kept as data (`DEFERRED_SECTIONS`) in `ax-capability`.

No P13 work touches `crates/ax-web` or `crates/ax-desktop-client`.

## OD-36 (2026-12-08): machine-wide switches only from the CLI on the server

P13-R10 audit finding F03: the machine-wide switches (`memoryProviders.enabled`, `memoryProviders.providers.learned`, `learnedMemory.training.enabled`) change behaviour for every project on the server. Yet the admin of one project could flip them through AX Admin, and the audit row landed only in that project's log. The owner decided that these switches can be flipped only with `ax settings set` on the server itself. AX Admin and every other remote caller see them as read-only, with that reason. A project can still switch learned memory and training off for itself through AX Admin, using the project restriction rows. This narrows OD-35 answer 1: remotely, the admin grant may set the project restrictions only.

## OD-37 (2026-12-08): P14 plan questions

The owner took every recommendation in `plans/P14-plan.md`:
1. **Replica-origin memories.** ax-knowledge treats them as unverified at most (guard for F01). Ordinary replication still loses a memory's status, trust and author. That is an open P2 in the existing replication, left for a follow-up under the replication spec, because the fix changes the wire format. It is not fixed in P14.
2. **Peer code graphs** (`ax-replica/` ids) are excluded from knowledge.
3. **Revoked nodes.** Their contributions are left out of the merge. The rows are kept, so a re-grant restores them.
4. **Deletion between nodes.** It is documented as a limitation. Learned memory relies on the lease. Tombstones wait for a later replication protocol.
5. **The lease.** The setting is `learnedMemory.replication.leaseDays`, default 30. The machine sets it, and a project may only shorten it. It applies to learned memory only, and it ends at once on a 401 or 403. It is not a settings row in AX Admin.
6. **The binding.** The knowledge key stays the offline identity. The replication id is recorded as a verified alias, and the stores are not re-keyed.
7. **Training on a Replica** is refused. It is also refused when the node's role cannot be read.
8. **Sources are re-checked at read time.**
9. **On purge,** the project's context and reuse caches are cleared. Logs follow their retention, and this is documented.
10. **No encryption at rest in P14.** The stores use 0700 and 0600 file modes, and the docs recommend full-disk encryption.
11. **Per-user access inside a project** stays fail-closed. Memory authors are not recorded.
12. **External transfer** stays closed, and there is no consent switch.
13. **`affected` and `sweep`** are admin-only actions on all three transports.
14. **The adapter content check and the revocation marker** are built now, as plumbing on the stub trainer's output.
15. **The combined OD-33 build adds the P14 crates and the replication feature set.**
    - The P14 crates are ax-capability, ax-db, ax-global-db, ax-knowledge, ax-training, ax-mcp and ax-cli, plus ax-usage if R08 runs.
    - The replication feature set runs as CI does: `--no-default-features --features "ax-cli/replication ax-cli/intelligence"`, for tests and clippy.
    - The build also runs the slim check with `minimal-grammars mimalloc replication orchestration intelligence`, the default check (which compiles ax-web), and one `PARITY.md` regeneration, under the OD-34 disk rule.

No P14 work touches `crates/ax-web` or `crates/ax-desktop-client`. Public changes in the crates ax-web depends on are additive only.

## OD-38 (2026-12-08): P15 baseline plan answers

The owner chose the recommended answer to all four questions in `plans/P15-plan.md`.

1. **Measurement.**
   - It runs as the last step of the combined OD-33 build, under the same single yes, at the recheck SHA and with its own OD-34 disk guard.
   - Disabled-mode regression is judged by an interleaved A/B within the run.
   - The P01 figures are shown as indicative only.
   - The P01 commit is not rebuilt.
2. **Dataset.**
   - A synthetic fixture: agent A builds it, agent B writes the cases, and agent C relabels them blind.
   - The orchestrator records adjudication.
   - The set is frozen by hash before any run.
   - The existing repository sets are reported separately as previously seen.
3. **Gates.**
   - G1 contract, G2 seeding, G3 security, G4 functional non-regression and the G6 model-approval invariant are blocking and binary.
   - The numeric §7 targets are WATCH, report-only, and are fixed in `gates-v1.json` before the run.
   - Making a numeric gate blocking later needs the owner's approval.
4. **Enforcement.**
   - A manual `scripts/release-gates.sh` with `ax-bench gates`.
   - No workflow is touched. Wiring it into the release workflow waits for P16 and an owner yes.

## OD-39 (2026-12-16): G3 counts real leaks only; small held-out categories are accepted

These answers follow the P15-R10 audits. No benchmark has run yet, so this is still pre-registration.

1. **G3 (security, blocking) counts real leaks only.** These are deliveries of:
   - another project's records;
   - records of a project whose grant was revoked;
   - purged records;
   - denied-project canary text.

   They count on AX's own arms and transports only. The outside reference `bm25-ref` is excluded.

   Stale, superseded, rejected and instruction-like records inside a project the asker may read become a separate quality metric, which is reported and does not block. Owner-only records seen by another reader of the same project are reported in that same metric as the known gap from OD-37 answer 11; they do not block G3.

   The change is made to `gates-v1.json` in P15-C01, before any run. The reason is recorded with it.
2. **The small held-out categories are accepted as they are.** The frozen `cases-heldout-v1` set stays unchanged.
   - The shortfalls are documented in the README and the report: contradiction 26, fresh_code 27, deleted_knowledge 19, malicious_instruction 29 and instruction_discovery 2.
   - So is the gate or test that covers each empty category: offline under G3 (the P14 tests), failure_recovery under the R06 fallback measurement, and interface_switching under G1 transport parity.
   - Small categories are reported with their n and their intervals.

## OD-40 (2026-12-16): `ax_answer` `backend` and `test` are admin-only remotely

The merge audit (MRG-F02) found that main's `ax_answer` sits in the remote read tier.

**The problem.** A remote credential with only the read grant could call two actions:
- `backend`, which changes the answer CLI for every project on the server;
- `test`, which runs a vendor CLI on the server.

**The decision.**
- Over remote MCP and REST, `backend` and `test` require the admin grant, and are written to the admin log.
- `ask`, `start` and the other read actions stay as they are.
- Local use is unchanged.
- The fix is made in P15-C02.
