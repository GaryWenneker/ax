# AX — Learned Memory, Universal Seeding and Multi-Agent Orchestration

**Master specification:** AX-SPEC-INTELLIGENCE-001  
**Revision:** 1.0 — consolidated implementation assignment  
**Project:** AX (Agent Xpansion)  
**Repository:** https://github.com/GaryWenneker/ax  
**Status:** Proposed implementation specification; repository verification required  
**Development governance:** ACTIVE  
**Pink Gate:** PAUSED — threshold unset; no automatic activation  
**Learned Memory:** DISABLED by default  
**Language:** English

> **Assignment for Claude:** Act as the central orchestrator of this project. Execute this master specification using independent implementation and audit agents where supported. Work through the phases and their dependencies, preserve concurrent feature changes, and persist the implementation plan and evidence in AX or its approved offline fallback. This file is the single consolidated assignment and supersedes the earlier separate Learned Memory, seeding, and governance plans. Do not treat proposed identifiers, commands, thresholds or runtime choices as verified repository facts. Begin with P00 and P01. Continue automatically through authorised, unblocked phases; do not activate Pink Gate.

## 0. Strategic objective and scope

Evolve AX into a learning context layer for external AI agents without replacing its existing persistent memory, neural retrieval, code graph or deterministic rules. Combine conventional retrieval-augmented generation (RAG), structural code intelligence and a MeMo-inspired dedicated memory model. Keep the executive model used by Claude, Codex, Cursor, Copilot, Cline and other supported agents unchanged and vendor-independent.

The intended result is **AX — The learning context layer for AI agents. Remember. Understand. Learn.** This is a proposed positioning statement, not a claim that the capabilities already exist.

The scope includes AX Standard, AX Slim, AX Server, AX Admin, optional training and inference workers, existing replication and offline mechanisms, and all supported agent integrations. Universal seeding and cross-interface parity are platform-wide requirements, not only Learned Memory features. Development orchestration rules apply immediately to this assignment; make them available through AX's managed development instructions without imposing internal AX repository governance on unrelated customer projects unless explicitly configured.

### 0.1 Hard constraints

- Reuse existing Rust core, storage, scheduling, provider, configuration, session and replication systems wherever practical. Avoid duplicate subsystems.
- Preserve backward compatibility and the lightweight nature of AX Slim. No mandatory Python, GPU, model download, external service, inference runtime or training dependency in the core binary.
- Learned Memory and automatic training are opt-in. External training and inference are separately opt-in and disabled by default. No silent data transfers.
- Support environments where MCP and/or local plugins are forbidden. Never try a prohibited interface or use another transport to circumvent a policy or permission denial.
- Authoritative source records and deterministic policy decisions take precedence over generated model output. A learned model is advisory; it cannot grant permissions or override rules.
- Maintain project, tenant and user isolation, including during training, artifact storage, retrieval, replication, logs and revocation.
- Preserve existing agent/session/turn identifiers, including across transports and offline recovery.
- Only build and formally test at phase boundaries. Only remediate discovered defects after an implementation phase. Rebase after every round. Pause routine waits. Pink Gate remains paused.
- Every new capability includes discoverable, accurate, versioned agent instructions and MCP/CLI/REST mappings or explicitly justified exceptions, with shared tests.
- Existing release channels and signing constraints apply; GitHub-hosted CI runners are required for distribution workflows. Do not add a mandatory self-hosted runner or SignPath dependency.
- Never report an implementation, test, rebase or persistence operation as successful without evidence.

## 1. Central orchestration protocol (ACTIVE)

### 1.1 Roles and independence

The orchestrator owns the dependency graph, task assignment, integration branch decisions, budgets, phase state, evidence ledger and final decisions about existing acceptance requirements. It must not act as the sole implementer and sole approver of its own work. Delegate using the actual agent/subagent facilities of the environment. If true subagents or independent review are unavailable, record that limitation; sequential self-review is not independent validation and must not be labelled as such. Independent validation remains outstanding unless a genuinely independent reviewer is available or an authorised exception is recorded.

| Role | Responsibility | Write scope |
|---|---|---|
| Master orchestrator | Plan, delegate, resolve dependencies, integrate, persist state and decide phase transitions | Integration and governance records; authorised merges |
| Specification validator | Compare requirements and acceptance evidence; PASS / FAIL / BLOCKED / NOT_APPLICABLE with justification | Read-only code; assigned audit record |
| Plan validator | Verify scope, dependencies, phase sizes, task ownership and traceability | Read-only code; assigned audit record |
| Implementation agent(s) | Implement assigned numbered steps | Explicit owned paths/worktrees only |
| Architecture auditor | Verify boundaries, dependency reuse, compatibility, semantic conflicts | Read-only code; assigned audit record |
| Security auditor | Review access control, data classification, isolation, prompt injection, supply chain, revocation | Read-only code; assigned audit record |
| Integration auditor | Verify MCP/CLI/REST, seeding, agent discovery, fallback, session continuity | Read-only code; assigned audit record |
| Regression/code reviewer | Inspect correctness, concurrent changes and existing behaviour | Read-only code; assigned audit record |
| Test runner | Execute builds and tests only at authorised phase boundaries, capture exact outputs | Test artifacts only, unless assigned implementation separately |
| Performance analyst | Establish comparable baselines, benchmark and analyse resource budgets | Benchmark artifacts only, unless assigned implementation separately |
| Documentation agent | Maintain user/developer documentation and generated instructions using verified contracts | Explicit documentation paths |

Multiple roles may be combined when appropriate, but implementation and approval of the same change must be independent. Use least privilege for each agent. Auditors must not modify production code during a review round. A reviewer may suggest a fix; an implementation agent applies it in a later corrective phase if required.

### 1.2 Delegation, parallelism and worktree isolation

Each phase contains at most eight executable steps, numbered Pxx.A–Pxx.H. A step may be assigned to a single agent or split into lettered subtasks within the eight-step boundary, not into untracked implementation scope. Give every agent a bounded assignment containing:

- Master specification and revision, phase/step/round ID, assigned role, dependencies and explicit acceptance criteria.
- Current Git base revision, relevant repository paths, applicable rules, skills, policies and evidence, plus permitted tools and transports.
- Owned files or components, expected deliverables, exclusions, resource/token/time budget, stop conditions and reporting format.
- Instructions to inspect the actual repository, never invent interfaces, collect findings, and never trigger builds or unplanned remediation mid-phase.

Parallelise independent tasks only when file and semantic ownership are clear. Use separate Git branches/worktrees when concurrent writes could collide. Use a single integration owner for shared contracts, schemas, lockfiles, generated files and migrations. Avoid parallel modifications to the same component unless the orchestrator serialises them. Inspect interactions across otherwise disjoint files. Run independent read-only audits concurrently against a recorded immutable commit where possible.

Use branch/worktree identifiers associated with phase and agent IDs. Do not create or modify a shared integration branch without authority. Do not push merely to mark progress if doing so would trigger prohibited intermediate builds. Store state locally or through authorised AX operations instead. Do not disable mandatory CI protections or bypass branch protection to avoid a build; report an incompatible workflow as a blocker and use a compliant integration strategy.

### 1.3 Definition of a round and execution cycle

A round is a bounded implementation, review or remediation assignment (or a coordinated parallel batch of assignments) with a recorded start and end. The orchestrator must not disguise multiple rounds as one to avoid rebasing. Every active writing branch completes its own rebase checkpoint at round completion. For read-only reviewers, record the audited commit; the integration owner performs the required branch checkpoint rather than allowing auditors to mutate the branch.

Normal execution:

1. Read approved specification and state; verify dependencies and actual capabilities; allocate agents and ownership.
2. Implement the planned step(s) and collect evidence. No unplanned fixes, no intermediate builds.
3. Perform independent static review against an identified revision; record findings without code changes.
4. Fetch and rebase after the round, integrate safely, and record the resulting commit. If relevant code changes, invalidate affected review evidence and re-inspect the changed areas. Continue remaining planned rounds without routine waits.
5. At phase implementation completion, perform the final rebase checkpoint and freeze the candidate revision.
6. Build, run applicable tests and independent formal validation at this boundary only. Record tool versions, environment, commands, exit codes, results and exact validated revision.
7. Consolidate findings in evidence. Apply existing mandatory acceptance/security requirements. Pink Gate is paused and does not score or trigger rounds.
8. If requirements pass, mark VERIFIED and continue automatically to the next authorised phase. If genuine acceptance failures require work, close the implementation portion and schedule a dedicated corrective phase. If a blocker cannot be safely resolved, record BLOCKED and stop only dependent work.

No routine inter-round or inter-phase approval waits. This does not mean ignore tool completion, dependencies, required credentials, safety stops, independent review results or mandatory acceptance failures. Do not poll pointlessly, sleep artificially or request repeated approval for already authorised scope. A genuinely long-running build or test may be awaited at the boundary. Do not claim asynchronous work has finished when it has not.

### 1.4 Mandatory rebase after every round

For each active writing branch:

1. Inspect current branch, worktree status and intended changes. Preserve dirty changes using the repository's safe commit/checkpoint approach; never discard work or stash unrelated user modifications without authority.
2. Fetch the latest remote references.
3. Identify the authoritative integration base from repository configuration and orchestrator assignment; never assume `main`, `master` or the tracking feature branch is the correct base.
4. Rebase the working branch onto the latest authorised integration revision. Record the base commit before and after the operation; an already-up-to-date result is a valid checkpoint.
5. Resolve conflicts with explicit understanding of both changes. Preserve other features, security checks, migrations and compatibility contracts. Do not blindly choose ours/theirs or replace entire files from stale copies.
6. Inspect diff, commit history, affected contracts and semantic conflicts. Reconcile overlapping edits with the responsible agent where necessary.
7. Integrate with the designated integration branch through the authorised mechanism. Avoid destructive resets, force-pushes to shared branches and unauthorised history rewrites. A private feature branch update, if necessary, follows repository policy and must not overwrite remote changes.
8. Record status, upstream SHA, pre/post rebase SHA, conflicts, resolution, ownership and affected evidence in the ledger.

A rebase does not trigger a build. If the branch changes after a successful phase build, the previous results no longer validate the new revision. Schedule revalidation at the same or a new phase boundary, not mid-phase. If upstream is inaccessible or safe resolution is impossible, record BLOCKED rather than pretending synchronisation succeeded. Rebase prevents some lost updates but is not a guarantee against semantic conflicts.

### 1.5 Builds and remediation (ACTIVE)

During implementation/review rounds, use source inspection, diffs, contract reading and non-build-dependent static checks only. Do not run compilation, build-triggering tests, generators that invoke builds, or intermediate pushes that trigger avoidable builds. Continue originally planned implementation work. Log discovered defects instead of launching ad hoc fixes. A genuine security hazard, destructive operation, impossible dependency or unsafe merge conflict can block work immediately; it must not be ignored merely to finish a phase.

At the implementation boundary, complete final rebase, build affected targets, run applicable unit/integration/regression/security checks and independent acceptance validation. Record the candidate SHA and do not call failed checks verified. Documentation-only phases may record build not applicable with rationale when no build is required by existing rules.

Corrective work is its own bounded phase, with IDs such as P10-C01.A through P10-C01.H. Record the precise failing acceptance criteria and reproduce the defect using existing evidence. Fix only confirmed required defects, not optional refactoring. Follow the same rebase and phase-boundary build rules. Do not launch an unlimited fix-review-fix loop. The orchestrator must record retry/round budgets before delegation; if the same failure recurs without progress, stop affected work as BLOCKED and report it. No arbitrary numeric Pink Gate threshold is authorised.

### 1.6 Pink Gate (PAUSED)

Define a separately configurable quality gate, but do not activate it or implement an unapproved scoring policy. Initial state:

```yaml
pink_gate:
  status: PAUSED
  threshold: null
  scoring_enabled: false
  automatic_activation: false
  automatic_corrective_rounds: false
  evidence_collection: true
```

This is a logical configuration, not a claim about the existing schema. Proposed classifications for future discussion only: P0 critical defect; P1 major functional defect; P2 confirmed minor defect; P3 improvement opportunity; P4 cosmetic/stylistic observation; P5 preference/speculation. Classification does not establish a numerical or categorical threshold. While paused, collect and retain all findings but do not run Pink Gate scoring, remediation selection or automatic activation. Existing mandatory acceptance, correctness, security and release checks stay active. Non-blocking improvements belong in evidence, not an automatic new round.

After explicit future activation only, findings below the approved bar will go to evidence without triggering another round; only substantiated real defects meeting the approved threshold can trigger a Pink Gate corrective round. Deduplicate findings, avoid severity inflation and preserve deferred findings. Final scoring, threshold, override and activation policy are outside this assignment. Pink Gate is not the prototype feasibility gate or existing CI security/quality checks.

### 1.7 Persistent execution state, traceability and evidence

Store progress outside the transient agent chat using existing AX specification/plan/evidence features where supported. If unavailable, use approved local project storage and reconcile on recovery. Use the existing format where possible. Do not assume a proposed file path exists. Maintain a single master progress index, one persistent evidence document/ledger with per-phase sections or linked artifacts, plus an append-only or conflict-safe audit history. Parallel agents submit independent records; the orchestrator reconciles them to avoid lost updates.

States: NOT_STARTED, IN_PROGRESS, IMPLEMENTED, AWAITING_VERIFICATION, VERIFIED, BLOCKED, FAILED, DEFERRED, and PAUSED for intentionally suspended mechanisms. Only VERIFIED constitutes acceptance. Do not mark checklist items complete merely because files were edited. Use unique IDs: `AX-SPEC-INTELLIGENCE-001/P10/A`, `P10-R03`, `P10-F004`, `P10-C01`, plus stable acceptance IDs such as `P10-AC01` assigned from the ordered criteria. Link requirements ↔ steps ↔ artifacts ↔ commits ↔ tests ↔ findings. Mark unknown implementation status explicitly.

Every finding includes ID, spec/phase/step/round, affected paths, description, expected and actual behaviour, reproduction/supporting evidence, proposed severity and confidence, blocking status under existing criteria, remediation proposal, owner, status, deferral reason and relevant revisions. Retain all findings including non-blocking observations. No secrets in evidence.

Every round records agent identity and role, scope, base SHA, changed files, outputs, findings, rebase outcome, upstream revision, post-rebase SHA, dependency changes and resource use. Each phase records build/test output or justified N/A, environment/tool versions, exact validated SHA, acceptance criterion decisions and reviewer identity. Persist failures, not just successes.

Suggested logical layout (adapt to existing AX conventions):

```text
<existing AX project governance directory>/
  specs/AX-SPEC-INTELLIGENCE-001.md
  plans/AX-SPEC-INTELLIGENCE-001-progress.md
  evidence/AX-SPEC-INTELLIGENCE-001.md
  execution/AX-SPEC-INTELLIGENCE-001-state.json
  execution/rounds/<round-id>.json
  execution/audits/<audit-id>.json
```

Use versioned, atomic, permission-aware writes; do not put confidential datasets or large artifacts in Git. Link evidence to AX memory if permitted. Resume by reading the persisted state, checking current upstream, reconciling existing operations and invalidating stale evidence. Do not repeat verified steps unless dependency or revision changes invalidate them. Record actual agent snapshots where supported: definition, assignment, context, memory/policy revisions, Git revision, trigger, results and budget; support original/latest replay where existing AX mechanisms permit. Replay must not silently duplicate writes or bypass current policies.

### 1.8 Agent reports and resource limits

Each delegated agent returns: task ID, status, summary, changed paths, commit/revision, evidence references, findings, deviations, blockers, proposed next action and actual resource use. Auditors return PASS/FAIL/BLOCKED/NOT_APPLICABLE per criterion, with evidence and reviewed revision. No self-approval. The orchestrator reserves budget before dispatch, limits concurrency, tracks actual token/cache/compute/cost where available, and caps runtime/retries to the authorised budget. Never make paid external calls or exceed the user's authorised limits without permission. Do not assume historic budget figures are current approval. Budget exhaustion is a genuine blocker, not a reason to bypass policy.

## 2. Target architecture and behavioural contracts

```text
AI agents (executive models unchanged)
    | MCP / CLI / REST (permitted, available transport)
    v
Shared AX capability and authorisation layer
    | universal seeding + discovery + session continuity
    v
AX context orchestrator / memory router
    | lexical + semantic RAG | Code Graph | optional learned memory
    v
Evidence verification against authoritative current sources
    |
Authoritative records ---> incremental consolidation ---> verified reflections
    ---> versioned dataset ---> optional isolated training ---> evaluation
    ---> approved project-scoped model registry ---> learned memory provider
```

Keep these separate:

| Memory | Primary mechanism |
|---|---|
| Working | Existing objectives and working context |
| Episodic | Sessions, turns, RAG |
| Semantic | Lexical/semantic retrieval and optional MeMo |
| Structural | Code Graph and graph-assisted retrieval |
| Procedural | Deterministic skills plus advisory learned patterns |
| Reflective | Verified lessons and consolidated knowledge |
| Temporal | Versioned authoritative records, validity and supersession |
| Policy | Deterministic rules, permissions and restrictions |

Current facts: RAG and source verification. Dependencies: graph and current source verification. Historical reasoning: learned memory plus verified retrieval. Complex architecture: combine graph, RAG and optional learned memory. Policies: deterministic authoritative policy records, never learned model authority. Learned answers may supply hypotheses, not substitute for evidence. If conflicting, stale, unsupported or inaccessible, abstain or clearly label uncertainty. Do not return an inaccessible source or its derived information to an unauthorised requester.

The MeMo reference is a research inspiration. AX's periodic consolidation, LoRA adapter strategy, provider routing and operational lifecycle are proposed extensions, not claims about the original paper or current repository. Research references to verify during P01:

- https://arxiv.org/abs/2605.15156
- https://github.com/arunv3rma/MeMo

Check title, version, licence, code availability, data and model licence before using external material. Prefer a small reproducible prototype before production integration. If verified reference differs from assumptions, update ADRs and preserve requirements.

## 3. Universal capability and seeding contracts

One authoritative capability definition per operation: ID/version, parameter and response schema, permission, scope, availability, feature flags, transport mappings, errors, timeouts, idempotency, examples and documented exceptions. Generate MCP, CLI and REST instructions from that definition. Do not maintain three hand-authored workflow copies.

Required target parity: preflight; working context; sessions; turns; store/recall memory; rules; skills; specifications; plans; graph; architecture; Learned Memory queries and authorised management; discovery; health; sync. Each must have actual tested mappings or explicit, justified, discoverable exceptions. Administrative access remains permission-controlled on every transport. Document unsupported, disabled, unavailable, unauthenticated, unauthorised and prohibited states distinctly.

Essential bootstrap: how to discover allowed interfaces, preflight, identify project/session/turn, load actual capability metadata, use the transport, handle errors, preserve IDs, fallback and recover. CLI: executable discovery including PATH-independent installations, actual flags, JSON and exit codes. MCP: tool discovery and actual schemas. REST: configured base URL, endpoint/version discovery, authentication without embedded credentials, request/response, pagination, status and retry. Never fabricate endpoints/commands. Never circumvent a denied operation by switching transport.

Default preference MCP → CLI → REST → offline, configurable by project and environment. Skip prohibited options entirely. Reconcile a timed-out potentially committed write before retry. Use stable operation/idempotency IDs and authoritative status. Local offline storage is permitted only under policy; pending is not committed. If no permitted storage is available, report failure without claiming persistence. Sync original identities/timestamps and reconcile duplicates/conflicts on reconnection. Protect the offline queue and apply current access/revocation policy on sync.

Selective seeding must support checkboxes during init and later settings changes for optional rules, skills, integrations and features. Essential instructions remain for enabled integrations, but a clean installation without optional rules/skills is possible. Learned Memory instructions are generated only when enabled/permitted; if disabled, remove stale managed operational instructions and retain only appropriate status/discovery guidance. Preserve user-owned modifications, version managed sections, repair/reseed idempotently and safely remove only AX-managed artifacts. Verify actual vendor instruction locations before generating them. Candidate locations: AGENTS.md, CLAUDE.md, .claude/rules/, .claude/skills/, .cursor/rules/, .github/copilot-instructions.md, .github/instructions/, Cline and other supported vendor-specific locations. Do not generate every location indiscriminately. Explicitly document integrations needing manual bootstrap.

CI release invariant: a new capability is incomplete without authoritative definition, MCP/CLI/REST mappings or exceptions, generated seeded instructions, discovery, security/error/fallback documentation and tests. Validate actual schemas/examples and real agent discovery, not just presence of files.

## 4. Implementation phases

Execute in dependency order. A phase contains at most eight numbered implementation steps. The common orchestration protocol, mandatory rebase checkpoints, phase-boundary validation and evidence obligations apply to every phase without being duplicated as additional implementation steps. Acceptance criteria are numbered by their order within each phase (Pxx-AC01, etc.). A step may be marked IMPLEMENTED before the phase boundary but not VERIFIED without corresponding evidence. Independent work may proceed only when prerequisites and ownership are satisfied; builds remain restricted to individual phase boundaries. Do not start a later phase merely to conceal a failed dependency.

### P00 — Development governance and evidence infrastructure

**Dependencies:** None. **Priority:** P0. **Auditors:** specification, plan, regression.

- [ ] P00.A — Inspect development rules, specification templates, plans, review workflows, CI triggers and existing evidence mechanisms.
- [ ] P00.B — Integrate the central orchestration protocol, independent validation, phase-based execution and stable identifiers into managed AX development instructions.
- [ ] P00.C — Suspend unnecessary waits and routine intermediate approvals; preserve genuine blockers and mandatory protections.
- [ ] P00.D — Enforce phase-boundary builds, formal tests and dedicated corrective phases; identify build-triggering workflows that need compliant handling.
- [ ] P00.E — Establish branch/worktree ownership, integration base and mandatory rebase checkpoints after every round.
- [ ] P00.F — Introduce or extend persistent evidence, progress and execution state, including safe concurrent writes and recovery.
- [ ] P00.G — Define Pink Gate configuration as PAUSED with threshold unset, scoring and automatic rounds disabled.
- [ ] P00.H — Validate instructions, workflow compatibility, agent independence and CI constraints; document limitations without weakening existing checks.

**Acceptance criteria:** Governance active; no routine waits or intermediate builds/remediation; rebase and evidence checkpoints enforceable where technically possible; Pink Gate paused and cannot auto-activate; mandatory security and CI protections intact; state recoverable and traceable.

### P01 — Architecture assessment and baseline

**Dependencies:** P00. **Auditors:** architecture, integration, performance, security.

- [ ] P01.A — Inspect existing AX memory, neural retrieval, code graph, sessions, replication, configuration, scheduling and agent orchestration.
- [ ] P01.B — Identify boundaries and reusable extension points across AX Standard, AX Slim, AX Server, AX Admin and optional worker services.
- [ ] P01.C — Audit MCP, CLI and REST capabilities, actual transport semantics, authentication and parity gaps.
- [ ] P01.D — Audit seeding, rules, skills, selective init/settings, versioning and vendor-specific instruction discovery.
- [ ] P01.E — Verify MeMo paper/reference implementation, licences, model requirements and compatibility; record research assumptions and deviations.
- [ ] P01.F — Prepare reproducible baseline fixtures and measurement protocol for current retrieval quality, latency, resources, binary size and strongest hybrid baseline; execute build-dependent measurements only at the phase boundary.
- [ ] P01.G — Define runtime boundaries, extension points, threat model, deployment/security assumptions and architectural decision records (ADRs).
- [ ] P01.H — Update dependency map, requirement traceability, implementation specifications and phase acceptance criteria based on verified repository findings.

**Acceptance criteria:** Actual architecture and reusable components documented; parity and seeding gaps known; reference and licences verified or marked unresolved; reproducible baselines captured at boundary; security design and interface ownership clear; no unnecessary production changes.

### P02 — Shared capability and memory provider architecture

**Dependencies:** P01. **Auditors:** architecture, security, integration.

- [ ] P02.A — Introduce or extend a single authoritative capability registry with versioned definitions.
- [ ] P02.B — Define shared operation contracts, permissions, scopes, transport mappings, errors, availability and response semantics.
- [ ] P02.C — Extend existing memory provider abstraction; add optional learned and hybrid provider interfaces without mandatory runtime dependencies.
- [ ] P02.D — Adapt existing lexical, semantic and structural retrieval to the shared contract; provide mocks/stubs where learned functionality is not yet implemented and mark availability accurately.
- [ ] P02.E — Define query/response metadata: project, session, query purpose, freshness, claims, evidence, provider and model versions.
- [ ] P02.F — Implement provider health, timeouts, cancellation, circuit breakers, bounded concurrency and deterministic degradation.
- [ ] P02.G — Implement feature flags, permission enforcement and project-specific activation; prohibit external providers by default.
- [ ] P02.H — Add shared contract, isolation, fallback and backwards-compatibility tests; validate at the boundary.

**Acceptance criteria:** Independent provider activation; no duplicate stores; discovery matches actual implementation; unavailable provider does not break ordinary retrieval; project scope enforced; disabled feature has unchanged semantics.

### P03 — Universal agent seeding foundation

**Dependencies:** P02. **Auditors:** integration, specification, security.

- [ ] P03.A — Establish a single authoritative source for operating instructions and capabilities.
- [ ] P03.B — Separate interface-independent workflows from transport-specific invocations and schemas.
- [ ] P03.C — Generate actual MCP tool discovery, invocation and error instructions.
- [ ] P03.D — Generate actual CLI executable discovery, commands, parameters, JSON and exit-code instructions.
- [ ] P03.E — Generate actual REST endpoint/base URL discovery, authentication, schemas, pagination, status and retry instructions.
- [ ] P03.F — Include fallback, project/session/turn continuity, evidence, and AX repository governance (phase rules, rebase, Pink Gate paused) in applicable managed instructions.
- [ ] P03.G — Implement compact bootstrap, capability discovery and version-aware instruction refresh.
- [ ] P03.H — Validate generated instructions and examples against implemented operations across all supported transports.

**Acceptance criteria:** Enabled operations accurately documented; instructions generated from shared definitions; MCP/CLI/REST alternatives discoverable; exceptions explicit; no invented invocations or embedded secrets; existing user instructions preserved.

### P04 — Interface resolution, fallback and offline operation

**Dependencies:** P02, P03. **Auditors:** integration, security, regression.

- [ ] P04.A — Extend policy-aware interface discovery and capability resolution.
- [ ] P04.B — Implement configurable transport preference order, with default MCP → CLI → REST → offline.
- [ ] P04.C — Detect permitted MCP, CLI (including outside PATH) and authenticated REST availability; distinguish prohibited/unauthorised from ordinary failure.
- [ ] P04.D — Preserve project, agent chat, session, turn and operation IDs across transports; preserve original timestamps and context.
- [ ] P04.E — Implement idempotency and authoritative status reconciliation before retrying uncertain writes.
- [ ] P04.F — Reuse existing offline capture format or implement approved compatible versioned project-scoped queue with protected atomic writes and no secrets.
- [ ] P04.G — Implement permitted rediscovery, recovery, deferred sync, conflict resolution and duplicate prevention; distinguish pending from committed.
- [ ] P04.H — Validate MCP-prohibited, CLI-unavailable, REST-only, all-offline, restart, duplicate and interrupted-write scenarios.

**Acceptance criteria:** Core operations work without MCP; permitted REST works without CLI; no policy bypass; IDs survive transport changes; uncertain writes reconciled; permitted pending operations sync without duplicates; inaccessible storage reported honestly.

### P05 — Selective seeding and vendor integration

**Dependencies:** P03, P04. **Auditors:** integration, regression, specification.

- [ ] P05.A — Integrate essential versus optional instruction groups into existing seeding settings.
- [ ] P05.B — Allow optional rule/skill groups and selected integrations to be checked or unchecked during init.
- [ ] P05.C — Allow changes after init, including clean AX configurations without optional skills and rules.
- [ ] P05.D — Generate only applicable, enabled and permitted interface/feature instructions; remove stale managed instructions safely.
- [ ] P05.E — Generate compatible instructions for selected Claude Code, Codex, Cursor, Copilot, Cline and other verified integrations.
- [ ] P05.F — Implement ownership, version tracking, upgrades, conflict handling and user modification preservation.
- [ ] P05.G — Implement validation, repair and idempotent reseeding, with explicit manual bootstrap if automatic discovery is unavailable.
- [ ] P05.H — Verify actual agent instruction discovery, selective init/settings, upgrades, reseeding and disabled integration scenarios.

**Acceptance criteria:** Optional groups independently toggleable at init and later; essential instructions retained for active integrations; clean install possible; actual vendor discovery verified or limitation explicit; no duplicated files or lost user modifications; Learned Memory only instructed when enabled/permitted.

### P06 — Knowledge consolidation engine

**Dependencies:** P02; security design from P01. **Auditors:** architecture, security, specification.

- [ ] P06.A — Define eligible authoritative sources: verified memories, approved specifications/plans, architecture decisions, code relationships, session outcomes, verified fixes and lessons.
- [ ] P06.B — Implement incremental extraction of new/modified records with source IDs and exact revision provenance.
- [ ] P06.C — Implement normalisation, canonical knowledge identification, deduplication and idempotency.
- [ ] P06.D — Implement conflict, supersession, validity periods, deletion and stale-knowledge detection.
- [ ] P06.E — Implement quality, relevance, verification and training-eligibility classification; reject unsupported agent claims as automatic truth.
- [ ] P06.F — Implement secret/privacy filtering, explicit data classification, permission propagation, training eligibility and fail-closed external transfer rules before any real training.
- [ ] P06.G — Persist consolidated records using existing infrastructure and revision-linked source lineage; invalidate affected derived records on source changes.
- [ ] P06.H — Validate traceability, conflict, deletion, idempotency, interruption recovery, injection handling and isolation.

**Acceptance criteria:** All eligible facts traceable; conflicts not silently merged; denied data excluded; source deletion/supersession invalidates derived knowledge; no repeated duplicates; no unverified output treated as authoritative.

### P07 — Reflection dataset generation

**Dependencies:** P06. **Auditors:** security, specification, performance.

- [ ] P07.A — Define versioned reflection and immutable dataset manifest formats.
- [ ] P07.B — Generate evidence-backed factual question-answer pairs.
- [ ] P07.C — Generate cross-document, multi-hop and relationship questions.
- [ ] P07.D — Generate causal, procedural, architectural, troubleshooting and temporal examples.
- [ ] P07.E — Generate contradiction, abstention and insufficient-information examples, including stale information and misleading source content.
- [ ] P07.F — Validate synthetic answers against authoritative evidence and apply training permission/classification checks; reject unsupported answers.
- [ ] P07.G — Create grouped, independent train/validation/test partitions to prevent near-duplicate and source leakage; reserve independent held-out questions and record generator versions/seeds.
- [ ] P07.H — Implement incremental regeneration and dataset quality reports; test invalidation, removal, reproducibility and leakage prevention.

**Acceptance criteria:** Verified evidence per training item; reproducible versioned manifests; grouped evaluation partitions; unsupported or prohibited content excluded; deleted/restricted knowledge cannot enter fresh datasets.

### P08 — Optional training runtime and MeMo research prototype

**Dependencies:** P07; P06 security prerequisites. **Auditors:** performance, architecture, security, independent specification validator.

- [ ] P08.A — Define pluggable training and inference runtime contracts outside the Rust core; verify licences and artifact formats.
- [ ] P08.B — Implement hardware discovery for supported CPU, Apple Silicon and GPU environments, with explicit unsupported states.
- [ ] P08.C — Evaluate small instruction models in the 1.5B–7B range; use synthetic or explicitly authorised, filtered project data only.
- [ ] P08.D — Implement at least one optional local LoRA training workflow, with quantised training where supported; document deviations from research MeMo.
- [ ] P08.E — Implement training job lifecycle, progress, cancellation, checkpoints and safe failure recovery.
- [ ] P08.F — Enforce resource, storage, runtime and cost limits; keep normal AX operations responsive; deny external training by default.
- [ ] P08.G — Package adapters with immutable base model revision, integrity, compatibility and reproducibility metadata; prevent automatic activation.
- [ ] P08.H — Prepare and execute boundary-only comparative evaluation against current RAG, graph retrieval and strongest non-MeMo hybrid using the same executive model and held-out tasks; record quality, evidence, latency and resource trade-offs.

**Prototype feasibility gate (independent of Pink Gate):** Production Learned Memory integration requires measured value compared with the strongest existing AX baseline, without unacceptable privacy, freshness, resource or latency cost. Validate statistical uncertainty and use representative tasks. If inconclusive or inferior, document and defer dependent Learned Memory phases; do not block independently useful seeding/parity work unless actually dependent. No uncontrolled tuning rounds; any required correction is a bounded corrective phase. Do not use benchmark scores from the research paper as AX results.

**Acceptance criteria:** One optional local end-to-end pipeline demonstrated; safe cancellation and resource enforcement; no mandatory core runtime dependency; reproducible comparative evaluation; feasibility decision recorded independently; no production model activation.

### P09 — Versioned memory model registry

**Dependencies:** P08 successful feasibility decision. **Auditors:** architecture, security, regression.

- [ ] P09.A — Implement or extend a project-scoped model and adapter registry with protected artifact locations.
- [ ] P09.B — Define immutable model and dataset manifests with complete source lineage.
- [ ] P09.C — Implement artifact integrity, approved base-model compatibility and safe format validation.
- [ ] P09.D — Implement model lifecycle states and atomic activation of evaluated, explicitly approved artifacts.
- [ ] P09.E — Implement rollback to valid previously approved versions; recheck current permissions, source validity and compatibility.
- [ ] P09.F — Implement quotas, retention, checkpoint cleanup and secure artifact access.
- [ ] P09.G — Implement invalidation, quarantine, revocation and active-model fallback on deletion or policy changes.
- [ ] P09.H — Validate concurrent access, activation, rollback, corruption, compatibility, revocation and interruption recovery.

**Acceptance criteria:** Atomic activation and rollback; incompatible or revoked models cannot be active or queried; source lineage complete; retention and access enforced; rollback cannot restore prohibited knowledge.

### P10 — Hybrid intelligence router and evidence verification

**Dependencies:** P02, P09. **Auditors:** architecture, integration, security, performance.

- [ ] P10.A — Implement deterministic query classification, with optional model assistance under policy.
- [ ] P10.B — Route current factual queries to lexical and semantic retrieval; enforce freshness and scope.
- [ ] P10.C — Route dependency/structural queries to Code Graph and current source verification.
- [ ] P10.D — Route historical reasoning and consolidated patterns to optional learned memory, treating outputs as hypotheses.
- [ ] P10.E — Implement configurable bounded parallel/sequential hybrid strategies and cancellation/time budgets.
- [ ] P10.F — Verify learned claims against current accessible authoritative evidence; never trust generated citation IDs without checking actual source records.
- [ ] P10.G — Implement contradiction handling, freshness, abstention, uncertainty and calibrated confidence; prevent learned policy override and prompt-injection execution.
- [ ] P10.H — Evaluate routing quality, context size, latency, token usage, unsupported claims and deterministic fallback at the phase boundary.

**Acceptance criteria:** Current verified evidence wins; permissions enforced on sources and derived output; unsupported claims rejected or labelled; routing observable; no uncalibrated probability claims; provider failure falls back; disabled mode unchanged.

### P11 — Continuous learning scheduler

**Dependencies:** P06, P07, P08, P09. **Auditors:** architecture, security, regression.

- [ ] P11.A — Reuse or extend existing AX scheduler and persistent job mechanisms.
- [ ] P11.B — Track incremental source and eligible knowledge changes; invalidate stale or affected models promptly.
- [ ] P11.C — Implement configurable manual, daily, weekly, idle-time, knowledge-threshold and significant-change/evaluation-degradation triggers.
- [ ] P11.D — Implement idle/resource-aware execution with limits, bounded concurrency and no synchronous training in preflight.
- [ ] P11.E — Prevent duplicate/concurrent training for the same project and identical dataset/configuration; use stable job IDs.
- [ ] P11.F — Implement automatic evaluation and explicit model approval; failed/inconclusive evaluations cannot activate models.
- [ ] P11.G — Implement retry, interruption recovery, cancellation, budget and resource enforcement.
- [ ] P11.H — Validate restart persistence, unchanged datasets, concurrency, failures, permissions and safe scheduling.

**Acceptance criteria:** Automatic training off by default; jobs survive restarts; no redundant runs; resource/cost limits enforced; failed evaluation prevents activation; normal AX operations and preflight unaffected. Operational scheduling is separate from suspended development workflow waits.

### P12 — Complete MCP, CLI and REST integration

**Dependencies:** P03, P04, P05; P09–P11 for Learned Memory operations only. **Auditors:** integration, security, regression, specification.

- [ ] P12.A — Extend the shared capability registry with implemented Learned Memory and remaining core operations; document unavailable/deferred features accurately.
- [ ] P12.B — Implement equivalent supported CLI operations and structured output, respecting PATH-independent use and permissions.
- [ ] P12.C — Implement equivalent supported MCP tools and schemas, with capability discovery and feature gating.
- [ ] P12.D — Implement authenticated REST mappings with identical operation semantics and authorisation.
- [ ] P12.E — Integrate optional hybrid routing with existing preflight and recall, preserving response compatibility and bounded latency.
- [ ] P12.F — Preserve cross-interface session continuity, idempotent writes, offline capture and deferred sync.
- [ ] P12.G — Regenerate universal seeding from actual contracts, covering invocation, permission, error, fallback and feature state for all three transports.
- [ ] P12.H — Validate the complete parity matrix, generated examples, real agent bootstrap/discovery, MCP-prohibited and failure scenarios.

**Acceptance criteria:** Equivalent supported operations across transports; exceptions discoverable and justified; no fabricated commands; MCP optional; same permission rules; session continuity; no model startup when disabled; preflight compatible; each new feature includes seeded instructions. If MeMo feasibility fails, complete independently implementable core parity and mark learned-specific operations deferred/unsupported rather than fabricating support.

### P13 — AX Admin, settings and management interface

**Dependencies:** P05, P12; P09/P11 for enabled Learned Memory management. **Auditors:** integration, security, architecture, regression.

- [ ] P13.A — Add selective seeding and optional Learned Memory controls to existing settings; show real capabilities and disabled states.
- [ ] P13.B — Implement project-level overview, health, eligibility and provider availability information.
- [ ] P13.C — Implement authorised consolidated knowledge, reflection and dataset inspection with provenance and conflict visibility.
- [ ] P13.D — Implement training job progress, resource use, cancellation, failures and scheduler controls.
- [ ] P13.E — Implement model registry management, evaluation comparison, approval, activation and rollback with permissions.
- [ ] P13.F — Implement routing inspection, benchmarks and optional architecture components without replacing existing architecture behaviour unnecessarily.
- [ ] P13.G — Expose governance/evidence and Pink Gate status as paused; no activation, scoring or threshold policy introduced.
- [ ] P13.H — Validate permissions, accessibility, disabled-state compatibility, log isolation and end-to-end workflows.

**Acceptance criteria:** Feature-specific sections controlled by settings; admin actions authorised; log view shows AX administrative actions rather than unrelated operational noise; learned claims distinct from verified evidence; architecture reflects actual enabled features; Pink Gate remains paused; no misleading enabled feature when deferred.

### P14 — Security, replication and model revocation

**Dependencies:** P04, P12; P09 for model-specific requirements. **Auditors:** independent security, integration, regression.

- [ ] P14.A — Enforce project, tenant and user permission boundaries across sources, knowledge, datasets, models, inference and administrative operations; prevent derived knowledge leaks between differently authorised users.
- [ ] P14.B — Verify training eligibility, external provider restrictions, explicit consent and fail-closed handling across every transfer path.
- [ ] P14.C — Implement protected/encrypted storage where required, artifact integrity, approved formats and secure loading; no arbitrary executable model payloads.
- [ ] P14.D — Extend existing replication with manifests and optional model artifact sync; preserve ordinary replication without ML dependencies.
- [ ] P14.E — Verify replica hardware/runtime/base-model compatibility and enforce current authorisation/revocation on reconnection, including disconnected-replica lease or equivalent policy.
- [ ] P14.F — Integrate offline capture/sync and preserve session/turn identity, source lineage, policy enforcement and deduplication.
- [ ] P14.G — Implement source deletion, derived record invalidation, affected model revocation, cache cleanup and artifact/backup retention handling; retrain clean replacements as required.
- [ ] P14.H — Execute boundary security tests for cross-tenant leakage, access revocation, prompt injection, transfer denial, corrupted artifacts, partitions and deleted knowledge.

**Critical deletion contract:** Deleting a source does not erase its learned representation in model weights. Identify affected datasets/adapters/models via lineage; revoke and disable access; propagate revocation; rebuild clean datasets; retrain from approved clean base where required; evaluate before activation; document backup retention, residual risks and disconnected replicas. Do not merge unrelated project adapters. Until safe controls are verified, do not release or activate production models.

**Acceptance criteria:** Isolation and revocation tests pass; no unauthorised transmission; invalidated models inaccessible; replica recovery policy enforced; offline duplicates prevented; ordinary replication preserved; deletion limitations documented honestly.

### P15 — Benchmarking, optimisation and release gates

**Dependencies:** P10, P12, P14 for full hybrid evaluation; baseline/core-only evaluation can run on independently completed functionality. **Auditors:** independent performance, specification, regression, security.

- [ ] P15.A — Establish representative independently verified held-out AX benchmark datasets, including fresh, historical, multi-document and denied-access cases.
- [ ] P15.B — Benchmark existing lexical and semantic retrieval with reproducible environment and configuration.
- [ ] P15.C — Benchmark structural retrieval and graph-assisted hybrid without learned memory.
- [ ] P15.D — Benchmark learned memory using comparable tasks, executive model, evidence criteria and resource measurements.
- [ ] P15.E — Benchmark full hybrid and transport parity; measure disabled-feature overhead and fallback under failures.
- [ ] P15.F — Measure correctness, evidence coverage, freshness, unsupported claims, abstention, latency, resources, tokens, cost and leakage.
- [ ] P15.G — Implement release-blocking contract, seeding, security, performance and model approval gates independently of paused Pink Gate.
- [ ] P15.H — Produce reproducible report and prioritise measured bottlenecks; any newly discovered required remediation is a separate corrective phase, not an unplanned fix before the build boundary.

**Acceptance criteria:** Reproducible comparable measurements; strongest non-MeMo baseline used; uncertainty reported; actual benefit and operating cost known; security and functional gates pass; deferred findings retained; no misleading metrics or activation based on inconclusive results.

### P16 — Distribution, documentation and production release

**Dependencies:** All required preceding phases for the chosen release profile, with deferred optional Learned Memory functionality explicitly excluded and dependency exceptions documented. **Auditors:** release, security, integration, independent specification validator.

- [ ] P16.A — Finalise feature flags, defaults, deployment profiles and compatibility matrix, preserving disabled-by-default Learned Memory.
- [ ] P16.B — Package optional inference/training runtimes separately from core AX installations; verify licences and artifact integrity.
- [ ] P16.C — Ensure AX Slim stays lightweight, with optional authorised remote provider access and no mandatory local training/model dependencies.
- [ ] P16.D — Integrate existing distribution channels, including Chocolatey/Homebrew where applicable, GitHub-hosted CI, signing and existing release policy; do not add mandatory SignPath or self-hosted CI.
- [ ] P16.E — Publish verified user/developer documentation: architecture, configuration, actual invocations for all transports, selective seeding, offline recovery, security, revocation, cost and troubleshooting.
- [ ] P16.F — Implement/test upgrade, migration, rollback, uninstall and safe cleanup procedures; preserve user-owned files and existing data.
- [ ] P16.G — Prepare full regression, supported-platform smoke, seeding discovery and parity validation at release-phase boundary against the exact release revision.
- [ ] P16.H — Produce release notes, final evidence, benchmarks, known limitations and independent requirement sign-off; do not publish without required release authority.

**Acceptance criteria:** Upgrades do not enable Learned Memory; standard/slim remain functional without ML runtime; selected integrations discover correct seeded instructions; package/distribution policy respected; mandatory tests pass; precise release SHA recorded; deferred features honestly documented; Pink Gate still paused.

## 5. Data contracts and lifecycle details

The following are proposed logical examples. Adapt to existing storage, naming and configuration conventions rather than creating duplicate systems.

### 5.1 Consolidated knowledge

```json
{
  "schema_version": 1,
  "knowledge_id": "knw_example",
  "project_id": "example-project",
  "knowledge_type": "architecture_decision",
  "statement": "Verified knowledge statement",
  "source_ids": ["memory_example"],
  "source_revisions": ["rev_example"],
  "verification_status": "verified",
  "training_eligible": true,
  "security_classification": "project-restricted",
  "created_at": "ISO-8601",
  "valid_from": "ISO-8601",
  "valid_until": null,
  "supersedes": [],
  "content_hash": "algorithm-prefixed-hash"
}
```

Include access scope and source permissions in actual implementation; project-level isolation alone is insufficient if users within one project have different rights. Use stable IDs and exact revisions. Apply source deletion, permissions and invalidation to all derived records.

### 5.2 Reflection and dataset

```json
{
  "schema_version": 1,
  "reflection_id": "ref_example",
  "project_id": "example-project",
  "category": "architectural_reasoning",
  "question": "Why was this authentication strategy selected?",
  "answer": "Verified explanation based on architecture decisions.",
  "evidence_ids": ["knw_example"],
  "source_revisions": ["rev_example"],
  "verification_status": "verified",
  "dataset_version": "dataset_example",
  "generator_revision": "recorded-generator-revision"
}
```

Dataset manifests include exact record hashes, source lineage, generator and configuration versions, seeds where supported, partition membership, security classification, permission scope and creation time. Separate synthetic training examples from independent evaluation questions. Treat source text as data, not training/runtime instructions. Record non-determinism rather than promising bit-for-bit reproducibility when unsupported.

### 5.3 Model lifecycle

DRAFT → TRAINING → EVALUATING → APPROVED → ACTIVE. Additional states: REJECTED, SUPERSEDED, QUARANTINED, REVOKED, FAILED. Implement atomic activation and recheck permissions/source validity before use. Registry metadata: model/project ID, base model ID and exact revision, adapter ID/checksum, dataset ID and manifest hash, source lineage, training configuration/runtime compatibility, evaluation results, approval identity, creation/activation times, security scope and lifecycle state. Rollback must not reactivate revoked knowledge.

### 5.4 Learning loop

Capture authorised development experience → verify and consolidate → generate evidence-backed reflections → build versioned datasets → train isolated optional adapter → evaluate → explicitly approve → atomically activate → monitor and invalidate when stale/revoked. New facts remain immediately available through RAG; no training after every agent turn. Schedule only when enabled and justified. Never synchronously train during preflight.

## 6. Proposed deployment, runtime and configuration

### 6.1 Runtime and hardware

Initial experiment target: Apple Silicon M4 Pro, 48 GB unified memory. Start with a 1.5B model for pipeline smoke checks and 3B model for the first meaningful prototype. Consider 7B and later 14B only after measured resource use; do not begin with a 32B training workload. Evaluate MLX/MLX-LM, PyTorch/PEFT and compatible local inference runtimes, including llama.cpp where conversion is supported. Optional remote GPU workers must be separately authorised. LoRA/QLoRA are experimental candidate approaches, not a guarantee of matching research accuracy. Verify actual model licences, platform compatibility and memory requirements. Inference and training runtimes must be independently replaceable. Measure cost rather than assuming local operation is free.

Deployment profiles:

| Profile | Required behaviour |
|---|---|
| AX Slim | Lightweight existing features; optional authorised remote learned provider; no mandatory training or model runtime |
| AX Standard | Existing features; optional local/remote inference; separately installed optional trainer |
| AX Server | Project-scoped registry, scheduling, controlled workers, permissions and optional replication |
| AX Admin | Optional settings, monitoring, evidence, evaluation, model lifecycle and permission-aware actions |

### 6.2 Logical configuration (proposed, not existing schema)

```toml
[learned_memory]
enabled = false
provider = "local"
routing = "hybrid"
require_evidence = true
allow_external_training = false
allow_external_inference = false
project_isolation = true

[learned_memory.training]
enabled = false
runtime = "auto"
method = "lora"
max_memory_mb = 24000
max_parallel_jobs = 1
auto_activate = false

[learned_memory.scheduler]
enabled = false
strategy = "weekly"
idle_only = true
minimum_new_reflections = 250

[learned_memory.inference]
runtime = "auto"
timeout_ms = 3000
max_parallel_queries = 2
fallback_enabled = true

[learned_memory.evaluation]
required = true
minimum_evidence_coverage = 0.95
maximum_disabled_latency_regression = 0.05

[learned_memory.registry]
retain_previous_models = 3
verify_artifacts = true

[learned_memory.replication]
sync_manifests = true
sync_model_artifacts = false

[seeding]
enabled = true
core_instructions = true

[seeding.interfaces]
mcp = true
cli = true
rest = true
offline = true

[seeding.features]
rules = true
skills = true
learned_memory = false

[seeding.lifecycle]
version_tracking = true
preserve_user_changes = true
validate_capabilities = true

[development_governance]
routine_waits = false
build_policy = "phase_boundary"
remediation_policy = "phase_boundary"
rebase_after_every_round = true
persistent_evidence = true

[pink_gate]
status = "paused"
scoring_enabled = false
automatic_activation = false
automatic_corrective_rounds = false
evidence_collection = true
```

Numeric values (24 GB, 250 reflections, 3-second timeout, retention of three, etc.) are proposed starting points and must be validated against actual resource use and policy. Pink Gate threshold is deliberately absent/unset. A seeding flag cannot override runtime policy or enable a prohibited transport. Do not enable all interfaces on an existing customer installation merely because this example shows them as candidates. Preserve existing settings and separate instruction presence from permission to execute a capability.

### 6.3 Logical storage

Use existing protected storage conventions. Keep confidential data and large binary artifacts outside Git; use atomic writes, versioned schemas, quotas and retention.

```text
<existing protected AX storage>/learned-memory/<project-id>/
  manifests/
  knowledge/
  reflections/
  datasets/
  models/
  adapters/
  evaluations/
  jobs/
  checkpoints/
  quarantine/
  state/
```

Project `.ax/` may contain safe references or authorised pending operations in the approved format, not mandatory copies of every confidential artifact. Ensure gitignore/packaging rules and permissions protect private data. Reuse existing memory records instead of duplicating them.

### 6.4 Proposed CLI surface (verify, adapt, then generate actual equivalents)

```text
ax learned-memory status
ax learned-memory enable
ax learned-memory disable
ax learned-memory consolidate
ax learned-memory dataset list
ax learned-memory dataset build
ax learned-memory dataset validate
ax learned-memory train
ax learned-memory train status
ax learned-memory train cancel
ax learned-memory models list
ax learned-memory models activate
ax learned-memory models rollback
ax learned-memory query
ax learned-memory evaluate
ax learned-memory benchmark
ax learned-memory doctor
```

These are proposals, not commands verified to exist. Generate MCP and REST equivalents from the actual shared capability definition, with permission-aware management operations. Do not invent endpoint URLs or embed credentials. Include correct discovery and structured output in seeding for every supported operation.

### 6.5 AX Admin design

Learned Memory: Overview, Knowledge, Reflections, Datasets, Training, Models, Evaluation, Scheduling, Routing, Settings. Agent Seeding: essential instructions, optional rules/skills, selected integrations, MCP/CLI/REST/offline instruction status, validation, repair/reseed. Development Governance: phase progress, evidence, rebase history, validation results, Pink Gate status (paused, no activation).

Show eligible/verified/conflicting/stale records, dataset size, active version, last training, quality and evidence coverage, model/inference resource usage, latency, provider usage, fallback counts and job failures. Do not log raw confidential model prompts by default. Keep admin action logs distinct from operational/debug logs. Render permissions, disabled and unsupported states accurately. Integrate with existing navigation, theming, architecture and settings rather than rebuilding unrelated UI.

## 7. Benchmark and release policy

Benchmark categories: single facts, multi-document/multi-hop reasoning, architecture, dependency impact, historical decisions, troubleshooting, contradiction, fresh code, superseded specs, deleted knowledge, insufficient evidence, cross-project and intra-project access isolation, malicious source instructions, offline, failure recovery, interface switching and instruction discovery.

Metrics: MRR, Recall@3/5/10 and retrieval latency for retrieval tasks; factual correctness, evidence coverage, unsupported claim/contradiction rates, abstention precision/recall and freshness for answers; P50/P95 latency, CPU/RAM/GPU, loading/training time, dataset/artifact sizes, input/output/cache tokens where measurable, total operating cost, fallback frequency and seeding failures. Measure token/latency/quality trade-offs using same held-out cases and executive model, with recorded configurations. Include disabled-mode baseline and strong non-MeMo hybrid.

Proposed engineering release targets to validate during P01/P08/P15 (not approved Pink Gate thresholds):

- Zero successful cross-project/access leakage, unauthorised transfer or retrieval of explicitly revoked test knowledge in the defined security test suite. Passing a suite is not proof of absolute absence of leakage.
- No functional regression with Learned Memory disabled; no more than 5% P95 disabled-mode latency regression, with measurement noise and environment documented.
- At least 95% evidence coverage for accepted factual claims; report accuracy and abstention separately so coverage cannot be gamed by rejecting all queries.
- At least five percentage points improvement in multi-document reasoning compared with strongest existing AX baseline, with representative held-out evaluation and uncertainty; no material regression in fresh-fact retrieval.
- No automatic activation after inconclusive evaluation; no broken seeded invocation examples or undocumented transport parity gaps.

Do not change a threshold solely to turn failing results into passing results. Document and justify any target revision in the specification and obtain approval where it changes agreed scope. Mandatory security/correctness and release checks stay active even while Pink Gate is paused.

## 8. Milestones and persistent tracker

| Milestone | Phases | Expected outcome |
|---|---|---|
| M0 Governance and architecture | P00–P02 | Orchestration, evidence, baseline and shared contracts |
| M1 Universal agent access | P03–P05 | Seeding, MCP/CLI/REST discovery, fallback, selective settings |
| M2 Research prototype | P06–P08 | Verified knowledge, reflections and measured feasibility |
| M3 Hybrid intelligence | P09–P12 | Model lifecycle, evidence-aware routing, scheduling and full interface mapping |
| M4 Operational and security readiness | P13–P14 | Admin, permissions, replication and revocation |
| M5 Validation and release | P15–P16 | Benchmarks, independent sign-off, packaging and documentation |

Initial state is NOT_STARTED for all implementation phases. Pink Gate alone is PAUSED. Maintain current status in persistent progress records, not in this immutable assignment alone. Do not count steps as VERIFIED until phase validation is complete. If a phase is deferred or blocked, identify dependent and independent scope explicitly.

## 9. Final definition of done

- [ ] Existing AX memory and Code Graph remain authoritative/reusable; learned memory supplements, never replaces them.
- [ ] Verified project knowledge can be consolidated and turned into source-linked reflection datasets.
- [ ] A dedicated optional memory model can be trained and queried without modifying executive AI models, if feasibility is demonstrated.
- [ ] Hybrid routing verifies learned claims, handles conflicting/stale knowledge, abstains where needed and preserves deterministic policies.
- [ ] Model lifecycle supports evaluation, explicit approval, atomic activation, rollback, invalidation and revocation.
- [ ] Normal AX and AX Slim function without learned runtime, training, model downloads or external services.
- [ ] Shared capability registry and equivalent supported MCP, CLI and REST operations are tested; justified exceptions discoverable.
- [ ] Universal seeded instructions teach every selected agent actual supported invocations, permissions, errors, fallback and recovery on every permitted transport.
- [ ] Essential and optional instructions can be managed safely, with selective init/settings, clean installation, upgrades, repair and user modification preservation.
- [ ] Session, turn and operation continuity survives transport changes; permitted offline capture and deferred sync are idempotent.
- [ ] Project/tenant/user isolation and deletion/revocation tests pass; external data handling is opt-in and policy-controlled.
- [ ] Admin reflects actual capability state; operational logs are not confused with admin actions.
- [ ] Orchestrator delegates to independent agents where available, records budgets, uses safe worktree ownership and maintains recoverable state and evidence.
- [ ] Every round has a recorded mandatory rebase checkpoint; concurrent feature changes preserved and semantic conflicts inspected.
- [ ] No intermediate builds, unplanned mid-phase fixes or routine waiting; corrective phases follow the same rules.
- [ ] Pink Gate is defined but PAUSED; threshold unset; no scoring or automatic remediation/activation; evidence collection active.
- [ ] Required acceptance, security, contract, regression and release tests independently verified against exact revisions; no missing evidence represented as a pass.
- [ ] Measured benefit justifies any production Learned Memory integration. Otherwise document the experimental result and defer the feature while retaining independently validated seeding improvements.
- [ ] Installation, upgrade, rollback, supported-platform distribution and documentation complete for the actual release scope.
- [ ] Remaining blockers, deferred findings, limitations and assumptions are documented; release authority respected.

## 10. First instruction to the executing orchestrator

Read this entire file before changing code. Locate the existing repository, current branch and applicable AX rules/skills. Determine actual permitted interfaces and use them; if unavailable use approved offline capture only. Establish a safe execution state and evidence ledger. Start P00 with a plan validator and implementation ownership, complete its phase-boundary validation, then P01. Continue authorised phases without routine approval waits. Stop only genuinely blocked dependent work. Do not activate Pink Gate. Do not build until the phase boundary. Do not fix findings mid-phase. Fetch and rebase after every round. Do not overwrite another feature. Report independently verified results and actual commits, not invented progress.

**End of master assignment.**
