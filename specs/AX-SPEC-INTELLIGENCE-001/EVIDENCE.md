# AX-SPEC-INTELLIGENCE-001: evidence ledger

One section per phase. Round and audit records sit in `execution/rounds/` and `execution/audits/`; the append-only history is `execution/audit-log.jsonl`. Failures and limitations are recorded as well as passes. No secrets.

## Execution environment (2026-12-06)

- Container: Linux cloud session; `cargo`/`rustc` at `/root/.cargo/bin`, Node 22 at `/opt/node22/bin`.
- ax MCP server: not connected. `ax` CLI: not on PATH. ax mode is **DEGRADED / AX: OFFLINE**. No `.ax/` directory exists in the checkout, so no offline manifest; state is persisted in this git-tracked directory, which is the repo's existing spec convention (`specs/<id>/SPEC.md` + `EVIDENCE.md`).
- Subagents: the Agent tool is available. Agents in this session share the same underlying model as the orchestrator. They run in separate contexts with role-limited write scope, which gives separation of context but not independence of model. This is recorded as limitation L5.

## Cross-cutting limitations and conflicts

| ID | Limitation | Effect | Handling |
|---|---|---|---|
| L1 | `.agents/rules/slim-ax-only.mdc` (priority 1000) requires the owner's yes before every local build, and forbids building in the cloud to get a binary to run or test. | Phase-boundary builds and build-dependent baselines (P01.F) cannot run autonomously in this cloud session. | Recorded as BLOCKED on owner approval. Doc-only phases record build N/A. |
| L2 | The spec asks for a rebase after every round; the session's git policy forbids force-pushing a published branch. | Rebase is safe only for unpublished commits. | Rebase local round commits onto `origin/main` before the first push; after publishing, integrate `origin/main` by merge. Each round records which. |
| L3 | No ax MCP or CLI. | No `ax_preflight`, no graph tools, no AX-native spec/plan store. | Plain Grep/Read; state in `specs/AX-SPEC-INTELLIGENCE-001/`. |
| L4 | `always-commit-and-push-finished-work` says to merge PRs; the session policy forbids opening a PR unless the owner asks. | No PR is opened. | Work is committed and pushed to `claude/new-session-ei5m3p` only. |
| L5 | Subagents share the orchestrator's model. The `subagents` rule asks every subagent to run ax preflight, which is impossible without ax. | Audits are context-independent, not model-independent. | Labelled as such. No step is called independently VERIFIED from the orchestrator's own review. |
| L6 | The spec header says "Proposed"; the ax spec rule says capture is not approval. | The spec is stored as received and not treated as approved beyond what its own text authorises (P00, P01, then unblocked phases). | Any change to scope is a draft for the owner. |

## P00: Development governance and evidence infrastructure

Base commit: `a7a5a83ad1fc44992b040e45311fd3044090b6a3`. Round: `P00-R01` (implementation, orchestrator), then `P00-R02` (independent audit).

| Step | Evidence | Status |
|---|---|---|
| P00.A | Inspected: `.agents/rules/*.mdc` (59 existing rules, including `slim-ax-only`, `subagents`, `always-commit-and-push-finished-work`, `docs-with-features`, `cli-mcp-parity-ide-rules`, `generated-files`, `english-only`), `.agents/skills/` (`ship`, `subagents`, `pr`, `pre-pr-check`), spec convention `specs/<date>-<slug>/SPEC.md` + `EVIDENCE.md` and `docs/specs/`, evidence locations `docs/evidence/`, `docs/audits/`, `.github/PIPELINES.md`, every workflow trigger (table below). | IMPLEMENTED |
| P00.B | `.agents/rules/development-orchestration.mdc` (CRITICAL, scope project, tag `ax-repo-internal`, not shared) holds roles, independence, delegation brief, phases/rounds, rebase checkpoint, evidence layout, IDs and states. Pointer added in `AGENTS.md` outside the AX-managed block. Frontmatter `authorisedBy` names the owner assignment as the authority for `status: approved`. The rule is not seeded to customers: the customer catalog is `crates/ax-policy/templates/rules/` (`seed.rs:14-115`, P01-F308), and the new rule is not in it (`ls` check, 2026-12-06). | IMPLEMENTED |
| P00.C | Rule section "Phases and rounds" item 6: no routine waits; genuine blockers stop dependent work only. | IMPLEMENTED |
| P00.D | Rule items 2–5. The build-triggering workflow inventory is below: nothing builds on a feature-branch push. | IMPLEMENTED |
| P00.E | Rule section "Rebase checkpoint after every round"; integration base `origin/main` (`git remote show origin`: HEAD branch main). | IMPLEMENTED |
| P00.F | `PROGRESS.md`, `EVIDENCE.md`, `execution/state.json`, `execution/rounds/`, `execution/audits/`, `execution/audit-log.jsonl`. Concurrency: one file per round/audit record, single writer each; only the orchestrator appends to the log and edits the index/ledger. Recovery: read `state.json` and the log, fetch, reconcile. | IMPLEMENTED |
| P00.G | `execution/state.json` → `pink_gate` (PAUSED, `threshold: null`, scoring/activation/auto-rounds false, evidence collection true); same block in the rule. No code reads it, so nothing can activate it. | IMPLEMENTED |
| P00.H | Independent audit `P00-R02`, see below. | see audit |

### Workflow trigger inventory (P00.D)

| Workflow | Automatic triggers | Builds code? | Effect on phase rule |
|---|---|---|---|
| `ci.yml`, `release.yml`, `deploy-site.yml`, `deploy-telemetry.yml`, `standalone-docker.yml`, `installers-live.yml` | none (`workflow_dispatch` only) | yes when dispatched | Never dispatched mid-phase. |
| `chocolatey.yml`, `homebrew.yml` | `workflow_call` (+ dispatch) | packaging | Only via release. |
| `dependency-policy.yml` | `pull_request` touching lockfiles, manifests, `.github/workflows/**`, Dockerfiles | dependency checks only | Avoid those paths mid-phase. |
| `dependency-monitor.yml`, `dependency-autofix.yml` | push to `main` on lockfiles; daily schedule | checks only | Not affected by feature-branch pushes. |
| `deploy-templates.yml` | push to `main`, and pull requests to any branch, on `deploy/**`, `render.yaml`, `.do/**`, `slim/ax-serve-repo.sh` | template validation plus container start-up tests (amd64, arm64) | Avoid those paths mid-phase. |
| `deploy-maintenance.yml`, `mcp-spec-monitor.yml` | weekly schedule | no | Unrelated. |

Conclusion: pushing `claude/new-session-ei5m3p` triggers no build. Workflows stay manual-only (owner suspension of 2026-10-11 respected; nothing re-enabled).

### P00 build/test boundary

Build: NOT_APPLICABLE. P00 changes only Markdown, JSON and one `.mdc` policy file. No Rust, TypeScript or workflow file changed, and no existing rule requires a build for policy docs.

### P00-R02 independent audit (2026-12-06)

Record: [execution/audits/P00-R02.md](execution/audits/P00-R02.md). Audited `fc79d37`. Result **FAIL** on documentation defects (P00.E, P00.F; P00-AC03, P00-AC06). Pink Gate, CI and security protections: PASS.

### P00-C01 corrective phase

Budget, recorded before work: 1 implementation round (P00-C01-R01, orchestrator) and 1 re-audit (P00-C01-R02, separate auditor). A second FAIL on the same criteria makes P00 BLOCKED.

| Finding | Fix |
|---|---|
| F001 | `state.json`: P00 steps A–G IMPLEMENTED, H AWAITING_VERIFICATION, phase AWAITING_VERIFICATION, rounds and last audit recorded. |
| F002 | Round end events appended to `audit-log.jsonl`; `rounds/P00-R01.json` corrected; P01 ledger stub below. |
| F003 | Rule section "Branches and worktrees": naming, path ownership, single integration owner, worktrees for concurrent writers, auditors record the audited commit. |
| F004 | Rule: integration base from repository configuration, recorded in `state.json` (`integration_base_source`). |
| F005, F006 | Workflow table and rule count corrected. |
| F007 | `authorisedBy` frontmatter; seeding exclusion verified: customer catalog is `crates/ax-policy/templates/rules/`, which does not contain this rule. |
| F009 | Rule sections "Recovery", round-record and finding-field templates, agent report format. |
| F010 | Justification: spec section 0 says "Begin with P00 and P01"; P01-R01 is read-only; P01 will not be VERIFIED before P00. |
| F011 | Rule references [[subagents]] and the L5 limitation. |
| F012 | `rounds/P00-R01.json` records the fetch (`origin/main` = `a7a5a83` at fetch time) and lists itself. |
| F008 | Deferred (P3): pointer in AGENTS.md plus triggers kept; `alwaysApply` stays false so customer-unrelated sessions are not burdened. |

## P01: Architecture assessment and baseline (in progress)

Round P01-R01: four read-only agents (P01.A/B architecture, P01.C transport parity, P01.D seeding, P01.E MeMo research) at base `a7a5a83`, plus the orchestrator's P01.F protocol. Reports live in `assessment/`.

| Step | Artifact | Status |
|---|---|---|
| P01.A, B | [assessment/P01-A-B-architecture.md](assessment/P01-A-B-architecture.md) | IMPLEMENTED |
| P01.C | [assessment/P01-C-transport-parity.md](assessment/P01-C-transport-parity.md) | IMPLEMENTED |
| P01.D | [assessment/P01-D-seeding.md](assessment/P01-D-seeding.md) | IMPLEMENTED |
| P01.E | [assessment/P01-E-memo-research.md](assessment/P01-E-memo-research.md) | IMPLEMENTED |
| P01.F | [assessment/P01-F-baseline-protocol.md](assessment/P01-F-baseline-protocol.md) | Protocol IMPLEMENTED; measurement BLOCKED (L1) |
| P01.G | [adr/P01-G-adrs-and-threat-model.md](adr/P01-G-adrs-and-threat-model.md) | IMPLEMENTED (ADRs PROPOSED) |
| P01.H | [assessment/P01-H-traceability.md](assessment/P01-H-traceability.md) | IMPLEMENTED |

### P01 boundary

- Build/test: **BLOCKED** (L1). The only build-dependent work is the P01.F baseline measurement, which needs the owner's yes and the owner's machine. Nothing else in P01 needs a build (no `crates/` change: `git diff a7a5a83 beab535 -- crates` is empty).
- Audit P01-R04 ([architecture](execution/audits/P01-R04-architecture.md), [security/integration](execution/audits/P01-R04-security-integration.md)): P01.H FAIL, AC05 BLOCKED, 13 findings.
- Corrective phase P01-C01 (budget 1 fix round + 1 re-audit, both used): re-audit [P01-C01-R02](execution/audits/P01-C01-R02.md) PASS for P01.H; F701–F706 and F801–F807 FIXED; housekeeping F901–F904 applied afterwards.
- Acceptance: AC01 PASS, AC02 PASS, AC03 PASS, AC04 **BLOCKED** (owner build approval), AC05 **BLOCKED** (owner decisions), AC06 PASS. Every audit is same-model (L5).
- Phase state: **BLOCKED** on owner decisions. Dependent P02 is blocked; nothing in P03–P16 can start without P02.

### P01 boundary measurement (OD-02: build here, once), 2026-12-06

Candidate `db04d5bb50c5fa16f03ca9a71d109c6cf466bdcb`, clean tree. rustc/cargo 1.97.0 (2026-07-07), Linux x86_64, 4 vCPU Intel Xeon @ 2.30 GHz, 15 GiB RAM. Raw outputs are in [evidence/P01-baseline-db04d5b/](evidence/P01-baseline-db04d5b/); the memory result is in [`benchmarks/memory/results/db04d5b….json`](../../benchmarks/memory/results/db04d5bb50c5fa16f03ca9a71d109c6cf466bdcb.json).

| Step | Command | Exit | Result |
|---|---|---|---|
| Memory benchmark | `scripts/memory-bench.sh` | 0 (39 s) | 19 questions: nDCG@10 0.632 (19 scored); Recall@5 0.667 and Recall@10 0.667 (15 scored; 4 have no relevant item); BM25 Recall@5 0.667; 5 abstentions; 17/19 `forbidden_absent`. Public LoCoMo/LongMemEval: `skipped` (no dataset). |
| Latency budgets | `cargo test -p ax-memory --release --test brain_scale cue_and_archive_search_stay_inside_budget_at_100k_rows -- --ignored` | 0 (112 s) | 100k rows: preflight p95 **4.72 ms** (budget 30 ms), recall p95 **3.88 ms** (budget 80 ms), 50 samples each |
| ax-neural measurements | `cargo test -p ax-neural -- --ignored --test-threads=1` | **101** | 5 passed. `locomo_recall_affix_against_production` failed: `benchmarks/memory/datasets/locomo10.json` is not checked in (documented in `benchmarks/memory/README.md`). |
| Rerun without LoCoMo | same with `--no-fail-fast --skip locomo_recall_affix_against_production` | 0 | All remaining measurement tests passed; reports: `SPEED-FRONTS.json`, `code-aware-retrieval-results.json`, `doc-comment-mrr-changes.json`, `docfn-affix.json`, `graph-discovery-results.json` |
| RSS sampler | `cargo test -p ax-neural rss` | 0 | 5 passed |
| Slim binary | `slim/build.sh native` (`release-slim`, features `minimal-grammars mimalloc replication`) | 0 (529 s) | `ax 2026.3.0 (headless)`, **47,322,576 bytes** (x86_64-unknown-linux-gnu, glibc, unstripped by the script) |

Notes: this is a cloud VM, not the owner's M4 Pro; latency figures are not comparable across machines. 19 questions are too few for statistical claims (P01-F502). LoCoMo stays unmeasured until the dataset is provided.

Cleanup: `CARGO_TARGET_DIR` (3.9 GiB in the scratchpad) and `slim/dist` deleted; disk use went from 15 GiB to 11 GiB. No binary kept.

### P01 acceptance (final)

| AC | Decision | Basis |
|---|---|---|
| P01-AC01 | PASS | P01-R04 architecture audit |
| P01-AC02 | PASS | P01-R04 security/integration audit |
| P01-AC03 | PASS | P01-R04 (licences re-verified; artifact licences UNRESOLVED and marked so) |
| P01-AC04 | PASS | Baselines captured at the boundary (table above); LoCoMo excluded for a missing dataset, recorded |
| P01-AC05 | PASS | P01-C01-R02 (no documentation defect left) + OD-01/OD-04 (ADRs accepted) |
| P01-AC06 | PASS | No `crates/` change in P01 |

**P01: VERIFIED** (same-model audits accepted under OD-03).

## P02: Shared capability and memory provider architecture (in progress)

### P02-I boundary run at `43614f0` (OD-05: build here, once), 2026-12-06

Raw output: [`evidence/P02-I-boundary-43614f0/`](evidence/P02-I-boundary-43614f0/) (`summary.txt`, `env.txt`, `clippy_intel-errors.txt`, `webui_typecheck-errors.txt`, `fmt-diffs.txt`).

| Check | Exit | Result |
|---|---|---|
| `cargo fmt --all --check` | **1** | Diffs in 16 files: 8 are origin/main's own (pre-existing, P02-I-F010), 8 come from the merge |
| slim check with intelligence / without / without replication | 0 / 0 / 0 | compiles |
| ax-intelligence tests | 0 | 209 passed |
| ax-mcp tests (default / with intelligence) | 0 / 0 | 626 / 632 passed |
| ax-cli intelligence tests | 0 | 5 passed |
| ax-orchestrator tests | 0 | 183 passed |
| clippy with intelligence, `-D warnings` | **101** | `items_after_test_module` in `crates/ax-mcp/src/tools.rs` (P02-I-F011) |
| default-feature check | 0 | old ax still compiles; its build script wrote into `crates/ax-web/web-ui` (P02-I-F012) |
| ax-admin web-ui typecheck | **2** | 10 errors in `src/memoryModel.test.ts`, identical on origin/main (P02-I-F009, pre-existing) |
| ax-admin web-ui tests | 0 | pass |
| slim release with intelligence | 0 | 48,287,952 bytes (+965,376 vs P01's 47,322,576) |
| dep_age | 0 | pass |

Cleanup: the 53 GiB target directory, the scratch worktree and the `p02-int` branch are deleted. Tracked old-ax files that the default check rewrote are restored with `git checkout`. Deleting the untracked old-ax build output (`dist/assets`, `node_modules`, `public/material-icons`) was refused by the session permission classifier. It stays uncommitted in the working tree for the owner to remove.

### P02-I-C01 corrective phase (budget: 1 fix round + 1 recheck)

R01 ([round record](execution/rounds/P02-I-C01-R01.json)):

- F011: moved `intelligence_writes` and `intelligence_tool` above `mod tests`.
- F010: formatted the 9 integration-owned files.
- After R01, `cargo fmt --all --check` (no build output) reports only origin/main's own 8 files. For `tools.rs` the remaining diff is byte-identical to main's.
- F009 and the main part of F010 are pre-existing and out of scope.
- Recheck (clippy with intelligence plus ax-mcp intelligence tests) needs a build and awaits the owner's yes.

### P02-I-C01-R02 recheck at `0f1550c` (OD-06: build here, once)

Raw output: [`evidence/P02-I-C01-recheck-0f1550c/`](evidence/P02-I-C01-recheck-0f1550c/). Round record: [P02-I-C01-R02](execution/rounds/P02-I-C01-R02.json).

| Check | Exit | Result |
|---|---|---|
| `cargo fmt --all --check` | 1 | Only origin/main's own 8 files remain (pre-existing, F010) |
| clippy `-D warnings` with intelligence (ax-mcp, ax-cli, all targets) | **0** | F011 closed |
| ax-mcp + ax-cli tests with intelligence | 101 → **0** | The first run stopped at `uninit_confirm::a_hook_that_cannot_be_cleaned_keeps_the_ax_directory`. The container runs as root, and root ignores the read-only hook (F013, environment, unchanged from main). The rerun without recompiling, with `--no-fail-fast` and that test skipped, passed: 42 binaries, **1031 passed, 0 failed** |
| slim check with intelligence | 0 | compiles |

Not run: the default-feature check, which builds old-ax `ax-web` (F012). Cleanup: 28 GiB target, worktree and scratch directory deleted.

**P02-I: VERIFIED.** Open, carried into P02: F003 (token scope, P2) and F012 (boundary process). Out of scope and pre-existing: F009, the main part of F010, F013.

### P02 boundary run at `3b4a0c7` (OD-07: build here, once), 2026-12-06

Raw output: [`evidence/P02-boundary-3b4a0c7/`](evidence/P02-boundary-3b4a0c7/).

| Check | Exit | Result |
|---|---|---|
| `cargo fmt --all --check` | 1 | Only origin/main's own 8 files (pre-existing, P02-I-F010) |
| clippy `-D warnings`, ax-mcp/ax-cli/ax-memory/ax-remote-client, without intelligence | **0** | clean |
| clippy `-D warnings`, same crates, with intelligence | **0** | clean |
| ax-memory + ax-remote-client tests | **101** | 391 passed, 2 failed. P02-C02-F01: `out_of_range_in_code_configs_are_clamped`, because `deadline_after(u64::MAX)` is not capped on Linux (`checked_add` succeeds). P02-C02-F02: `folder_sync::s7_unreadable_files_and_folders_keep_their_memories`, root ignores mode `0o000`; the test is unchanged from main (environment, like P02-I-F013) |
| ax-mcp + ax-cli tests with intelligence (root-only hook test skipped) | **0** | 1045 passed, 0 failed |
| slim check with / without intelligence | 0 / 0 | compiles |

Not run: the default-feature check (P02-I-F012).

### P02-C02 corrective phase (budget: 1 fix round + 1 recheck)

R01: `deadline_after` now clamps the timeout to 1..=`MAX_TIMEOUT_MS` before adding it to the clock (F01). F02 is environmental and pre-existing; no change. The recheck (ax-memory tests) needs a build.

### P02-C02-R02 recheck at `6042d86` (OD-08)

- ax-memory clippy (`--all-targets -D warnings`): **0**.
- ax-memory + ax-remote-client tests, root-only `folder_sync` s7 skipped: **392 passed, 0 failed**.
- Raw output: [`evidence/P02-C02-recheck-6042d86/`](evidence/P02-C02-recheck-6042d86/). Build output deleted.

### P02 acceptance

| Criterion | Decision | Basis |
|---|---|---|
| Independent provider activation | PASS | Config tests (per-kind switches, order, restrict-only) pass |
| No duplicate stores | PASS | No new table (R05 audit); providers wrap `ax-memory` |
| Discovery matches implementation | PASS | Registry snapshot and coherence tests pass |
| Unavailable provider does not break ordinary retrieval | PASS | Fallback tests pass; ordinary retrieval unchanged and unwired |
| Project scope enforced | PASS | F02 fixed (`ResolvedProject`); isolation tests pass |
| Disabled feature has unchanged semantics | PASS | Layer off by default; tiers identical; compatibility tests pass |

**P02: VERIFIED** (same-model audit under OD-03).
- Carried forward: F05, F06, F07 (draft ADR-004 note for the owner) and F10, per [P02-C01 decisions](plans/P02-C01-decisions.md); P02-I-F012.
- Pre-existing and out of scope: P02-I-F009, the main part of P02-I-F010, P02-I-F013, P02-C02-F02.

### P03 boundary at `35fa576` (OD-09)

| Step | Exit | Result |
|---|---|---|
| fmt | 1 | Only the 8 files of inherited debt (main and the merged feat/ax-intelligence); no hunk from P03, checked by blame |
| clippy (plain) | 101 | `type_complexity` in `seeding.rs`; fixed in `aa12b08c` (`CatalogCell` alias) |
| clippy (intelligence) | 101 | Same error |
| tests (ax-capability, ax-policy, ax-installer, ax-mcp) | 101 | 1122 passed, 2 failed (see P03-C02) |
| tests (intelligence), slim checks, default check | 101 | One compile error: `seeding_cmd.rs:200`, `import_request` takes `&Target` and got a `SeedScope` |

Raw extracts: [`evidence/P03-boundary-35fa576/`](evidence/P03-boundary-35fa576/).

### P03-C02 corrective phase (budget: 1 fix round + 1 recheck)

R01 (orchestrator):
- **C02-F01 (P1, build):** `init_request` passes the `Target` through to `import_request`.
- **C02-F02 (P3, test):** `an_existing_clinerules_keeps_text_before_and_after_the_ax_block` wrote the bare base block. Since P03-R03 the template is the base block plus the managed sections, so that fixture is neither current nor a legacy text, and keeping it is correct. The fixture is now the current template, unstamped.
- **C02-F03 (environmental):** `a_policy_file_that_cannot_be_removed_is_named` (`agents.rs`, unchanged since main) relies on a 0555 folder blocking removal. Root ignores that. It is skipped in the root boundary run, like P02-I-F013.
- **C01-F01:** `ax configure --remove-internal` now reindexes the policy after a removal, as the MCP action does.
- **C01-F02:** `managed::write_shared` takes the project root. A link, or a linked folder, that leads outside the project is not written. Seeding reports it as kept, and `ax install` CLI-only reports it in a note. A dangling link inside the project gets its target created atomically. Two new tests cover this.
- Open (P4/P5, carried to P05): C01-F03 to F07.

### P03-C02 recheck at `b340c0e` (OD-10)

| Step | Exit | Result |
|---|---|---|
| fmt | 1 | Same 8 inherited files; no P03 hunk |
| clippy (plain, intelligence) | 101 | `type_complexity` in `ax-policy/tests/instructions_validation.rs:211` |
| tests (libs + intelligence) | 0 | **2192 passed, 0 failed**, 3 ignored (root-only tests skipped: F013, C02-F02 of P02, C02-F03) |
| slim check (with/without intelligence), default check | 0 | Pass |

The independent recheck audit of `b340c0e` found **FAIL** on one P3 issue (C02-A-F01): whole IDE files under a link that leads outside the project still stopped the seed. It found no write outside the project. It also reported C02-A-F02 to F04 and F06 (P4/P5, carried to P05), and C02-A-F05 (P4, no tests for the kept paths), which is fixed below.

Raw extracts: [`evidence/P03-C02-recheck-b340c0e/`](evidence/P03-C02-recheck-b340c0e/).

### P03-C03 corrective phase (budget: 1 fix round + 1 recheck)

R01 (`781e6d8c`):
- The clippy type is now a `FeatureCheck` alias.
- C02-A-F01: dedicated IDE files, a new `.clinerules` and CLI-only whole files under an outside link are reported as kept. The check runs before any folder is created.
- C02-A-F05: two tests cover a `.claude` folder linked outside the project.

The recheck (clippy, and the ax-policy and ax-installer tests) needs the owner's yes.

### P03-C03 recheck at `781e6d8` (OD-11)

- **ax-policy + ax-installer tests: 735 passed, 0 failed.** The root-only C02-F03 test was skipped. The two new outside-link tests pass.
- **Clippy, exit 101 for both feature sets.** These two lints were hidden earlier, because clippy stopped at the first crate that failed:
  - `manual_pattern_char_comparison` in `instructions/reference/mod.rs:420`.
  - `match_like_matches_macro` in `ax-mcp/src/tools.rs` `built_feature`, which fires only when every feature is on, because each arm is a `cfg!` constant.
- **Recheck audit of `781e6d8`: FAIL**, on two P3 findings that predate C03 but leave the outside-link fix incomplete:
  - C03-A-F01: the legacy Cursor rule was deleted through a link to a shared folder.
  - C03-A-F02: files in a linked dotfiles folder made a fresh project count as an existing install, so the seed wrote nothing.
  - C03-A-F03 to F05 (P4/P5) are carried to P05.

Raw extracts: [`evidence/P03-C03-recheck-781e6d8/`](evidence/P03-C03-recheck-781e6d8/).

### P03-C04 corrective phase (budget: 1 fix round + 1 recheck)

R01:
- The two clippy lints are fixed: a char array pattern, and `#[allow]` with a reason on the cfg-constant match.
- C03-A-F01: the legacy rule is removed only when it is inside the project.
- C03-A-F02: install history counts only files inside the project.
- A test covers both.

### P03-C04 recheck at `aaf9f92` (OD-12)

- **ax-policy + ax-installer tests: 736 passed, 0 failed.** This includes the new linked-dotfiles test.
- **Clippy, exit 101.** The same two lint kinds turned up in two more files: the char pattern in `ax-mcp/tests/instructions_transports.rs:380`, and the `cfg!` match in `ax-cli/src/commands/instructions_cmd.rs` `built`. This time clippy reached every crate in the set and reported nothing else.
- **Recheck audit of `aaf9f92`: PASS.** Three P5 findings (C04-A-F01 to F03) are carried to P05.

### P03-C05 corrective phase (clippy only)

R01: both remaining lints are fixed the same way as in C04. A sweep of every file P03 changed found no other instance of either pattern. The `cfg!` matches whose last arm panics are not flagged. The recheck is clippy only and needs the owner's yes.

### P03-C05 clippy recheck at `04aaa73` (OD-13)

- clippy with and without intelligence (`--all-targets -D warnings`, ax-capability, ax-policy, ax-installer, ax-memory, ax-remote-client, ax-mcp, ax-cli): **0 errors, 0 warnings**.
- Raw extracts: [`evidence/P03-C05-recheck-04aaa73/`](evidence/P03-C05-recheck-04aaa73/). Build output deleted.

Combined boundary evidence for P03 at the final code:
- Library and intelligence tests: 2192 passed, 0 failed at `b340c0e`.
- ax-policy and ax-installer tests: 736 passed, 0 failed at `aaf9f92`. These are the only crates changed after `b340c0e`, apart from one `#[allow]` attribute each in ax-mcp and ax-cli and two test-file patterns.
- Slim and default checks passed at `b340c0e`.
- fmt shows only the 8 inherited files.
- Clippy is clean at `04aaa73`.

### P03 acceptance

| Criterion | Decision | Basis |
|---|---|---|
| Enabled operations accurately documented | PASS | R04 registry and transport checks pass |
| Instructions generated from shared definitions | PASS | R01/R02 plus C01 generation; residual hand-written CLI sentences are C01-F05 (P4, carried to P05) |
| MCP/CLI/REST alternatives discoverable | PASS | Reference renderers, `ax instructions`, golden tests |
| Exceptions explicit | PASS | Exception lists checked against the registry for every transport and feature set |
| No invented invocations or embedded secrets | PASS | R04 validation tests pass |
| Existing user instructions preserved | PASS | Managed blocks with a version and hash; edited blocks kept; no write, delete or history read through links that lead outside the project (C02–C04) |

**P03: VERIFIED** (same-model audits under OD-03).
- Carried to P05: C01-F03 to F07, C02-A-F02 to F04 and F06, C03-A-F03 to F05, C04-A-F01 to F03.
- Environmental (root-only test): C02-F03.

### P04 boundary at `d61348d` (OD-16)

| Step | Exit | Result |
|---|---|---|
| fmt | 1 | Same 8 inherited files; diff sizes equal to P03's (no P04 hunk) |
| clippy (plain, intelligence; `--keep-going`) | 0 | Clean |
| tests, libraries | 101 | 1937 passed, 1 failed: `ax-offline` `a_read_only_spool_reports_an_error`. The root check reads `USER`, which this container does not set. |
| tests, intelligence (ax-mcp, ax-cli) | 101 | 1097 passed, 2 failed (see below) |
| slim check (with/without intelligence), default check | 0 | Pass |

The two intelligence-test failures:
- `catalog_payload_is_recorded_and_bounded`: the default `tools/list` grew to 24,430 characters, over the 24,000 ceiling, because of the P04 `externalChatId` and `status` parameters.
- `every_test_that_starts_ax_uses_a_temporary_home`: `error_exit_codes.rs` names `ax_mcp::` only for a type, and the text check reads that as running MCP in-process.

Raw extracts: [`evidence/P04-boundary-d61348d/`](evidence/P04-boundary-d61348d/).

### P04-C02 corrective phase (budget: 1 fix round + 1 recheck)

R01:
- The new schema descriptions are trimmed by 214 characters. The ceiling is raised deliberately to 24,500, with the reason in the test: these are P04's required id and reconciliation parameters.
- `error_exit_codes.rs` reads the exit-code round trip through ax-offline.
- The spool test detects root through `/proc/self` as well as `USER`.

### P04-C02 recheck at `2e99201` (OD-17)

- clippy with and without intelligence (`--all-targets --keep-going -D warnings`, 9 crates): **clean**.
- ax-offline, ax-mcp and ax-cli tests: **1246 passed, 0 failed**. The three failures from the boundary run pass. The root-only tests were skipped as before.
- Raw extracts: [`evidence/P04-C02-recheck-2e99201/`](evidence/P04-C02-recheck-2e99201/). Build output deleted.

Combined boundary evidence for P04 at the final code:
- Library tests: 1937 passed, 0 failing after C02. The one boundary failure, in ax-offline, passes in the recheck.
- ax-mcp and ax-cli tests: 1246 passed, 0 failed.
- Clippy is clean.
- Slim and default checks passed at `d61348d`. C02 changed only tests and schema description text.
- fmt shows only the 8 inherited files.

### P04 acceptance

| Criterion | Decision | Basis |
|---|---|---|
| Core operations work without MCP | PASS | Resolver and writer chain; scenario tests 1–3 |
| Permitted REST works without CLI | PASS | REST transport with a configured host; REST-only scenario |
| No policy bypass | PASS | A forbidden transport is never tried. Refusals stop the chain, including unrecognised CLI failures. Import checks what the submitter may write (C01). The transports configuration is enforced where ax acts (OD-15). |
| IDs survive transport changes | PASS | Import keeps the original ids, times and chat id. `ax tool` id flags go to the real keys. |
| Uncertain writes reconciled | PASS | Operation ledger and `status` lookup; interrupted-write scenarios |
| Permitted pending operations sync without duplicates | PASS | Restart and duplicate scenarios |
| Inaccessible storage reported honestly | PASS | UNPERSISTED/BLOCKED paths; all-offline scenario |

**P04: VERIFIED** (same-model audits under OD-03).
- Owner decisions: OD-14 (remote upload stays open to write clients), OD-15 (enforce and report now; automatic client-side fallback in P12), OD-17 (tools/list ceiling 24,500).
- Carried to P05: R05-F05, F07, F08, F09; C01-F01 to F05; no override for a refused remote event; `ax_status` MCP transport reporting.

## P05: selective seeding and vendor integration

Rounds:
- R01: selection model, integrations, mode and groups
- R02: ownership core
- R03: surfaces, removal, vendor table, Learned Memory
- R04 and R04b: P04 carry-overs, and revocation at import
- R05: scenario tests

The R06 audit found **FAIL**: one P2 (submitter mismatch fell back to local authority) and three P3s. C01-A and C01-B fixed them. OD-18 decided that a broken project `ax.json` fails closed. The C01 re-audit found **PASS**, with one P3 and the P4 residuals fixed in C02.

The boundary run at `66a32e0e` (OD-19) is in `evidence/P05-boundary-66a32e0`:
- fmt shows only the existing drift;
- the slim and default checks pass;
- 3,120 tests passed and 5 failed, and clippy reported 3 lints.

C03 fixed both. The recheck at `f6ed00a9` (OD-20) passed: clippy is clean on all seven crates, with and without intelligence, and 1,809 tests pass. The evidence is in `evidence/P05-C03-recheck-f6ed00a`.

### P05 acceptance

| Criterion | Decision | Basis |
|---|---|---|
| Optional groups independently toggleable at init and later | PASS | `--enable-group` and `--disable-group` on init and configure; `ax_seeding` apply; scenario tests |
| Essential instructions retained for active integrations | PASS | The bootstrap is not a catalog item; clean install keeps bootstrap and AGENTS.md |
| Clean install possible | PASS | `--clean` scenario |
| Actual vendor discovery verified or limitation explicit | PASS (limitation explicit) | Vendor table with source and status; `ax doctor` vendor_discovery; docs/INSTRUCTIONS.md |
| No duplicated files or lost user modifications | PASS | Stamp ownership, removal only of unmodified ax content, mode exclusivity, CRLF and idempotence scenarios |
| Learned Memory only instructed when enabled/permitted | PASS | Section gated on `memoryProviders.providers.learned`; on and off tests |

**P05: VERIFIED** (same-model audits under OD-03).

Carried forward (P4/P5):
- legacy submitter records without a hash;
- `ensure_inactive` moves a user's sibling file;
- the local key check pools every announced server;
- `--force-ide` and the pack/MCP-tool CLI writes (documented);
- the openat window (documented);
- keyed stamps (P14.A);
- the admin settings page (P12/P15).

## P06: knowledge consolidation engine

Rounds:
- R01: the `ax-knowledge` core: model, store, schema, canonical ids, config gate, project key
- R02: read-only source adapters (memories, spec and plan revisions, graph edges, session outcomes)
- R03: the engine: run, dedup, conflicts, supersession, invalidation, classification, secret quarantine
- R04: surfaces: `ax learned-memory`, `ax_learned_memory` (unlisted), capability, remote gating, docs
- R05: scenario tests

The R06 audit found **FAIL**: two P2s (an incremental run differed from a rebuild; a superseded record stayed eligible) and four P3s. C01-B and C01-A fixed them. The C01 re-audit found **PASS**; C02 fixed its two P4s.

The boundary at `6c5b2380` (OD-21) stopped at a compile error in `ax-knowledge` (`evidence/P06-boundary-6c5b238`). C03 fixed it and 14 clippy lints under the OD-22 check loop.

The recheck at `8957af00` passed: clippy is clean with and without intelligence, the three checks pass, and fmt shows only the existing drift. The disk filled during the run, so two test targets were rerun once (OD-23); they passed. In total 3,274 tests pass. The evidence is in `evidence/P06-C03-recheck-8957af0`.

### P06 acceptance

| Criterion | Decision | Basis |
|---|---|---|
| All eligible facts traceable | PASS | Lineage with exact source revision; `every_record_traces_to_an_existing_source_at_its_exact_revision`, `every_record_traces_to_exact_source_revisions` |
| Conflicts not silently merged | PASS | Conflict records, both sides `conflicted`; `contradicting_memories_open_a_conflict_and_are_never_merged`, `near_duplicates_are_linked_not_merged` |
| Denied data excluded | PASS | Eligibility rules, secret quarantine, private scope; `a_secret_is_quarantined_and_its_text_is_nowhere_in_the_store`, `a_private_memory_is_owner_only_confidential_and_not_eligible`, `no_record_may_leave_the_machine`, `the_crate_has_no_http_or_socket_dependency` |
| Source deletion or supersession invalidates derived knowledge | PASS | Invalidation drops text; `valid_until` on supersession; `deleting_purging_and_disabling_a_memory_invalidate_its_record`, `a_memory_supersedes_link_and_a_superseded_spec_revision_end_validity` |
| No repeated duplicates | PASS | Canonical ids; `the_same_statement_in_two_memories_is_one_record_and_a_second_run_changes_nothing`, `rows_behind_the_cursor_are_consolidated_and_match_a_rebuild`, `an_interrupted_run_over_real_adapters_resumes_and_converges` |
| No unverified output treated as authoritative | PASS | Classification; `candidate_untrusted_and_rejected_memories_are_never_verified`, `session_outcomes_are_never_verified_even_after_a_refresh`, `instruction_like_memories_are_flagged_and_never_verified_or_eligible` |

Also covered: off by default (`off_by_default_nothing_runs_and_nothing_is_created`, CLI and MCP equivalents) and project isolation (`two_projects_have_two_stores_and_never_read_each_other`).

**P06: VERIFIED** (same-model audits under OD-03).

Carried forward:
- the remote non-admin tool listing for `ax_learned_memory` (P12);
- the REST surface through `Capability.rest_exception` (P12);
- records derived from private sources are invisible locally until per-user ACLs exist (P14);
- a quarantined record's `source_revision` hashes over secret fields (documented);
- false positives from the instruction-like "act as" pattern.

## P07: reflection dataset generation

Rounds:
- R01: the reflection record (§5.2), the reflections store and the immutable dataset manifest
- R02: deterministic template generators for 13 categories (no model, no network)
- R03: validation, grouped partitions with a held-out set, and the leakage check
- R04: build, regeneration and revocation, the quality report, `ax learned-memory dataset …` and the `ax_learned_memory` dataset actions
- R05: scenario tests

The R06 audit found **FAIL**: one P1 (deleted text could survive in old datasets when the event feed was purged), one P2 (an invalidated reflection could never return) and four P3s.
- C01-A fixed them by reconciling every build against one knowledge snapshot, allowing revival, sweeping orphan folders and other fixes.
- C01-B made templates safe for T3, added discoverability, kept fresh datasets from citing deleted or restricted records, and added unknown-subject abstentions.

The C01 re-audit found **PASS**. C02 fixed its P3 (the feed high-water mark) and P4 (evidence-free items are evaluation-only), plus several P5s.

The boundary at `c6dd7e48` (OD-24) compiled with no errors and showed 7 clippy lints. C03 fixed them, filled in the golden values, and aligned two unit tests with the leak-first check order.

The recheck at `17b96ead` passed: clippy is clean with and without intelligence, the three checks pass, and fmt shows only the existing drift. After the OD-25 library rerun at `e00a137f`, 2,075 tests pass and 0 fail. The evidence is in `evidence/P07-boundary-c6dd7e4` and `evidence/P07-C03-recheck-17b96ea`.

### P07 acceptance

| Criterion | Decision | Basis |
|---|---|---|
| Verified evidence per training item | PASS | Validation (evidence exists, active, verified, eligible, at the recorded hash, supported answer); evidence-free items are evaluation-only; `every_dataset_item_traces_to_existing_evidence_at_the_manifest_hashes`, `evaluation_only_groups_never_enter_training` |
| Reproducible versioned manifests | PASS | Content-addressed `dataset_version`, generator revision, seeds and config in the manifest; `the_same_inputs_and_seed_give_the_same_dataset_and_another_seed_another`; golden id and item JSON pinned in `p07_golden` |
| Grouped evaluation partitions | PASS | Union-find groups; held-out first with its own seed; leakage gate before any write; `groups_and_questions_stay_in_one_partition_and_held_out_is_isolated`, `the_leakage_check_fails_crafted_splits` |
| Unsupported or prohibited content excluded | PASS | Token-support check, secret scan, T3 detectors, ineligible-text runs, access and classification checks; `prohibited_and_unverified_content_never_enters_a_dataset`, `no_rendered_template_variant_reads_as_an_instruction_or_a_secret` |
| Deleted/restricted knowledge cannot enter fresh datasets | PASS | Snapshot reconciliation every build, revocation with item deletion, feed gap detection; `deleted_disabled_and_restricted_memories_revoke_old_datasets_and_stay_out_of_new_ones`, `purged_events_still_revoke_the_old_dataset`, `purging_the_newest_events_keeps_the_high_water_mark` |

Also covered: incremental regeneration (`changing_one_memory_touches_only_the_reflections_citing_it`), dry run (`a_dry_run_writes_nothing_and_predicts_the_next_dataset`), off by default, and no transfer (`a_build_permits_no_transfer`).

**P07: VERIFIED** (same-model audits under OD-03).

Orchestrator decisions within the plan, recorded for the owner:
- generation is template-only, with no model;
- robustness items never cite invalidated, quarantined, owner-only or above-Internal records;
- unknown-subject abstentions cite no evidence and are evaluation-only.

Carried forward:
- one dominant source can form a single giant group (suspected);
- a one-bit side channel through unknown-subject selection;
- valid rows and built datasets are never retired;
- the snapshot loads every event after the cursor;
- an old unknown-subject abstention is not revoked when the subject later gains evidence;
- propagating deletion into models (P14);
- the REST surface (P12).

## P08: optional training runtime (plumbing under OD-26)

Plan: `plans/P08-plan.md`.

Rounds:
- R01–R05: types and store, runner, evaluation, surfaces, scenario tests with a stub trainer.
- R06 audit: FAIL, with one P2 (an MCP-started trainer outlived its supervision when the daemon exited).
- R06 spec validation: PASS.
- C01: fixes. Its re-audit PASSed.
- C02: residuals.
- C03: boundary lints and two test-only fixes.

Boundary and recheck: `evidence/P08-boundary-a6b3776`. Clippy is clean with and without intelligence. 2,210 tests pass. The slim and default checks pass.

| P08 criterion | Result | Evidence |
|---|---|---|
| One optional local end-to-end pipeline | PASS with the stub trainer (a real model is deferred, OD-26) | `a_full_job_ends_in_a_verified_draft_adapter`, `a_dry_run_plans_from_train_and_validation_items_and_a_job_runs_to_a_draft` |
| Safe cancellation and resource enforcement | PASS | cancel within grace and kill after grace, wall/output/memory limits, `a_shutdown_stops_and_records_a_supervised_job`, `one_training_job_runs_per_machine_across_projects`, `recovery_kills_marked_processes_whose_leader_is_gone` |
| No mandatory core runtime dependency | PASS | `ax-training` has no ML crate; the trainer is an external program that must be configured |
| Reproducible comparative evaluation | PARTIAL: only the retrieval baseline is measured; the learned side and the graph and hybrid baselines are deferred | `the_retrieval_baseline_is_measured_and_feasibility_stays_not_measured` |
| Feasibility decision recorded independently | PASS: `not_measured` (no capable hardware, OD-26) | `evaluations/feasibility.json` cannot be positive without a learned-side measurement |
| No production model activation | PASS | adapter state `draft` only, no activation path |

**P08: VERIFIED** under OD-26 (same-model audits under OD-03). The feasibility gate is not measured, so P09–P11 and the Learned Memory parts of P12–P14 are deferred.

Owner decisions: OD-26, OD-27 (the job store is merged in P11.A) and OD-28 (the boundary build).

Carried forward:
- storage retention and quota (P14);
- a content hash for base models (P09);
- including the trainer in the job id (P11.E);
- the stub bin target;
- coalescing progress writes, and an allow-list for remote hyperparameters;
- the macOS window between spawn and recording the process group;
- the seeded sections mention training unconditionally: resolved in P08-C04 (OD-29);
- the graph and hybrid baselines.

## P12: complete MCP, CLI and REST integration (core parity under OD-26)

Plan: `plans/P12-plan.md` (owner answers OD-30, OD-31).

Rounds:
- R01–R06: the capability registry, discovery, the generic REST route, idempotency, provider routing (opt-in, off by default), instructions and the parity matrix.
- R07 audit: FAIL with one P2 (REST answered Lean content). Fixed in C01; the re-audit passed.
- C02: boundary lints and formatting.
- C03: nine boundary test failures fixed. This included the confirmed F11: REST calls shared the MCP chat state.
- C04: a duplicate call in the end-to-end check script.

Boundary (OD-32, OD-34): the first run found no compile errors, and both clippy runs were clean. The full recheck at `51b71204` passed:
- clippy with and without intelligence;
- 3,753 tests;
- the slim and default checks;
- `tools/ax_agent_e2e.py` 48 of 48 after C04.

Evidence: `evidence/P12-boundary-337d7bae/`. Learned query and model operations are recorded as deferred (OD-26). Carried: N07 (P4), F10, the SV-F05a remainder, the F03 test gap, and P5 N02–N05.

## P13: AX Admin, settings and management interface (implemented and audited, not built)

Plan: `plans/P13-plan.md`, with the owner's answers in OD-35 and OD-36.

Rounds:
- R01–R09: the capability registry, settings rows, the knowledge list, seeding check and repair, `ax_admin` (admin log and governance), the admin UI pages, the cross-crate tests and the docs.
- C01: the fixes from the R10 audits.
- C02: OD-36.
- C03: stale texts (re-audit N01 and N02).

Audits:
- `execution/audits/P13-R10-audit.md`: PASS.
- `execution/audits/P13-R10-spec-validation.md`: PASS.
- `execution/audits/P13-C02-reaudit.md`: PASS.

No changes in `crates/ax-web` or `crates/ax-desktop-client`, checked with git. The note on the approved ax-admin spec waits for owner review as `docs/specs/ax-admin/DRAFT-P13-pages.md`.

Nothing is compiled or run yet. The phase becomes VERIFIED only on the evidence of the combined build (OD-33). That build adds:
- the ax-admin and ax-global-db tests;
- the web UI's `npm ci`, `npm run typecheck` and `npm test`;
- the Playwright spec, recorded as NOT_RUN.

## P14: Security, replication and model revocation (implemented and audited, not built)

Plan: `plans/P14-plan.md`, with the owner's answers in OD-37.

Rounds:
- R01–R09:
  - the `affected`/`sweep` capability and the deferred `learned_artifact_replication` section;
  - the replication binding and lease;
  - knowledge sources, peer graphs and `source_revoked`;
  - secure delete and file modes;
  - the read-time source check;
  - the adapter content check and revocation marker;
  - server exchange filtering of revoked nodes and replica refusal;
  - surfaces, reply-cache clearing on purge;
  - tests and docs.
- C01: the fixes from the R10 audits:
  - a fail-closed `Detached` lease;
  - the lease applied at read time (OD-37 q5);
  - a training source re-check;
  - re-enrolled nodes stay excluded until they are trusted;
  - a typed replication refusal;
  - a fixed remote cache-clear error text;
  - the call-log client name;
  - a real offline import test.

Audits:
- `execution/audits/P14-R10-audit.md`: PASS.
- `execution/audits/P14-R10-spec-validation.md`: PASS.
- `execution/audits/P14-C01-reaudit.md`: PASS, no regressions, four P5 notes.

Open: the pre-existing P2 in ordinary replication (F05/SV-F01), accepted under OD-37 q1 and documented in `docs/LEARNED_MEMORY.md`. No changes in `crates/ax-web` or `crates/ax-desktop-client`, checked with git.

Nothing is compiled or run yet. The phase becomes VERIFIED only on the evidence of the combined build (OD-33).

## P15: benchmarking, optimisation and release gates (baseline; implemented and audited, not built)

Plan: `plans/P15-plan.md` (owner answers OD-38, OD-39, OD-40). The learned parts are deferred (OD-26).

What exists:
- `crates/ax-bench` (`publish = false`, not in the shipped binary): retrieval arms, transport overhead, fallback, leakage, resources, gates and the report.
- `benchmarks/intelligence/`: a synthetic fixture, 60 dev cases and 407 held-out cases (blind relabel, adjudicated), `gates-v1.json`, and `FROZEN.json` (blake3 hashes fixed before any run).
- `scripts/release-gates.sh`: run by hand only, with the OD-34 disk guard. No workflow is touched.
- Blocking gates: contract, seeding, security G3 (real leaks only, OD-39), functional non-regression, and "no model can be activated". The numeric targets are reported only.
- Held-out categories below 30 cases are accepted and documented (OD-39). The ones with no cases are covered by other gates and tests.

Rounds: R01–R09, C01a, C01b, C02, and the merge of main f0748efae (`execution/rounds/`).

Audits:
- `execution/audits/P15-R10-audit.md`: FAIL (F01, G3 definition), closed in C01a.
- `execution/audits/P15-R10-spec-validation.md`: PASS.
- `execution/audits/P15-R10-security.md`: FAIL (S01, S02), closed in C01a.
- `execution/audits/P15-C01a-reaudit.md`: PASS.
- `execution/audits/MERGE-f0748efa-and-P15-C01b-audit.md`: FAIL (MRG-F01 compile error), fixed in 9388cfb66. MRG-F02 led to OD-40, fixed in C02.
- `execution/audits/P15-C02-reaudit.md`: PASS. 13 of 14 findings closed, C01a-F06 partly closed. Six new findings: one P4 (`ax-bench gates` accepts a judging binary that has no build commit; the script path is not affected) and five P5. No held-out cited id fails the whole-token rule.

Nothing is compiled or run yet, and no metric is measured. The measurement runs at the end of the combined build (OD-33, OD-38).

## P13–P15 combined boundary build and P15 measurement (VERIFIED)

Evidence: `evidence/P13-P15-combined-cedd613/` (README, build and measurement summaries, test counts, e2e log, the five gate verdicts, held-out and dev reports). Held-out results: `benchmarks/intelligence/results/cedd613833c9a6576a955904b1e8444714ed0b21.json`.

- Build (head 6d8c2ede2): 6,548 tests passed and 0 failed. Clippy is clean in the plain, intelligence and full feature sets. The slim, default and binary builds pass, and the admin web UI passes 1,156 tests. `tools/ax_agent_e2e.py` scored 46 of 50; the 4 failures come from main.
- Release gates at cedd61383 (run 5), not blocked:
  - G1 contract, G2 seeding, G3 security (real leaks only, OD-39), G4 non-regression (6,890 plain + 1,408 intelligence tests) and G6 (no model can be activated) PASS.
  - G5 is watch only: evidence recall@10 0.326 against a proposed 0.95, preflight p95 overhead 5.3 % against a proposed 5 %, accuracy 0.447.
- Runs 1–4 were blocked by gate-script and test-assumption issues, fixed in C5–C9 (`execution/rounds/COMBINED-P13-P15-build.json`).
- The held-out split ran five times on unchanged retrieval code, and its quality figures were identical every time. Held-out v1 is spent.
- Audit: `execution/audits/COMBINED-P13-P15-build-audit.md`, PASS. F1–F4 (P4) and F5 (P5) are carried.
- All build output was deleted afterwards (OD-34).
