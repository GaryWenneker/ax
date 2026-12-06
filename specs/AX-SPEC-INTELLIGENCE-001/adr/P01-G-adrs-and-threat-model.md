# P01.G: runtime boundaries, ADRs and threat model

Task: AX-SPEC-INTELLIGENCE-001/P01/G, round P01-R03; amended in corrective round P01-C01-R01. Role: orchestrator (architecture synthesis), built only on the P01.A–F reports in `../assessment/`. Base commit `a7a5a83`. Date 2026-12-06.

**Status: ACCEPTED** by the owner on 2026-12-06 (OD-01, OD-04). ADR-000 is decided: option 1.

## Runtime boundaries

| Boundary | Inside | Outside | Source |
|---|---|---|---|
| Rust core (slim ax: `ax-cli --no-default-features`, `ax-mcp`, `ax-memory`, `ax-neural`, `ax-graph`, `ax-db`, `ax-offline`, `ax-policy`, `ax-orchestrator`) | Capability registry, provider trait, router, consolidation, dataset manifests, registry metadata, scheduling, seeding | Training, LoRA, model weights, Python | P01-A-B §B; spec 0.1 |
| Optional worker (separate process, separate package) | Training and inference runtimes (MLX/PyTorch/llama.cpp candidates) | Any authority over permissions or policy | spec 6.1; P01-F404 |
| AX Admin (`crates/ax-admin` + `web-ui`) | Views and actions through remote MCP tools with scope checks | Direct DB access | P01-F112 |
| Old ax (`ax-web`, `ax-desktop-client`, `web`/`desktop`-gated code) | Nothing new | Everything in this spec | `slim-ax-only` rule |

## ADR-000: Reuse of the unmerged `feat/ax-intelligence` work (BLOCKING P02)

- **Context:** `origin/feat/ax-intelligence` (tip `891c8200`, 2026-11-30) holds the approved spec `docs/specs/ax-intelligence/SPEC.md` (revision 2, approved 2026-11-29). It also holds a crate `crates/ax-intelligence` with providers, router, circuit breaker, budget, privacy/policy gate, versioned storage, a job runner with SQLite lease and fencing, learning, proposals and evaluation. Its EVIDENCE.md reports 296 tests and 123/123 mutants. The crate is not merged into `main` (the tree is absent from `origin/main`; `--is-ancestor` is inconclusive in a shallow clone). It covers much of P02.F/G, P04, P10.E and P11 (P01-F101). Proof that the work is unmerged: `crates/ax-intelligence` is absent from `origin/main`'s tree (`--is-ancestor` alone is inconclusive in this shallow clone, P01-F704). Its `provider/` module is a model gateway, not a memory provider. Spec P02.C's "extend existing memory provider abstraction" therefore describes new work (ADR-004).
- **Options:**
  1. **Rebase and merge `feat/ax-intelligence` first, then build this spec on it (recommended).** Spec 0.1 forbids duplicate subsystems. Its decisions D3 (REST layer), D4 (storage), D6 (JSON config) and D11 (scheduler) already answer open questions here.
  2. Treat it as reference only and build new: duplicates a tested subsystem.
  3. Build this spec independently and merge later: guaranteed semantic conflict.
- **Reconciliation required before merging (P01-F703):** option 1 brings in a second job runner (D11) beside `ax-orchestrator` (P01-F104), a new `~/.ax/intelligence.db` (D4), and its own learning/versioning beside the `ax-neural` registry (ADR-006). A merge must name, for each, whether it is kept, moved onto the existing component (D11 already plans to move onto orchestration), or dropped.
- **Owner decision needed.** Merging is the owner's call: it is an approved spec of its own, with a pending owner test and a build that needs approval.

## ADR-001: Authoritative capability registry

- **Context:** No single definition exists. Schemas, dispatch, discovery tiers, remote permission tiers and CLI flags are maintained in six or more places (P01-F201, F208, F212).
- **Proposal:** a data-first registry owned by `ax-remote-client`, which is already the shared home of the MCP version table, is linked by ax-mcp and ax-admin, and does not pull in the indexing engine (see `specs/2026-12-04-mcp-dual-era/EVIDENCE.md`, "Registry location"). The orchestrator is the single integration owner of this crate's registry module. One entry per operation holds: id/version, JSON schema, permission tier, scope, availability/feature flag, CLI mapping, REST mapping, errors and idempotency. MCP `tools/list`, remote tiers and seeded instructions are generated from it. `ax tool <name>` already gives CLI coverage of every MCP tool (P01-C), so the CLI mapping is first `ax tool`, then the native subcommand where one exists.
- **Consequence:** P02.A/B. Local/remote tier divergence (F212) becomes a reviewed table instead of drift.

## ADR-002: Error taxonomy and exit codes

- **Proposal:** stable error codes covering `unsupported`, `disabled`, `unavailable`, `unauthenticated`, `unauthorised`, `prohibited`, `invalid`, `conflict` and `timeout_uncertain`, mapped to MCP error data, distinct CLI exit codes and HTTP status. Existing exit codes 0/1/2 stay valid; new codes are additive and documented (P01-F203).

## ADR-003: REST surface

- **Proposal:** follow ax-intelligence D3. A versioned thin layer in the remote server, `/v1/projects/{project}/…`, calls the same dispatch as MCP under the same bearer auth, scopes and limits, and its OpenAPI is generated from the ADR-001 registry. The ax-web `/api/*` (old ax) is not extended (P01-F202, F204). Local or slim installs without a remote host get REST only by running `ax mcp remote serve` on loopback with a token. Otherwise REST is reported as `unavailable`, and P04-AC "permitted REST works without CLI" applies only where a REST host is configured (P01-F806).

## ADR-004: Memory provider trait and learned memory as advisory

- **Context:** There is no memory/retrieval provider trait. Extension points are `neural::runtime::Backend`, `orchestrator::exec::Runtime`, `ContextProvider` and `offline::engine::Importer` (P01-A-B).
- **Proposal:** a `MemoryProvider` trait in a slim crate, with lexical, semantic and graph implementations wrapping the existing code, and `learned` as an optional implementation that returns hypotheses only. Outputs are verified against current source records before use (spec 2, P10.F). If ADR-000 option 1 is taken, the trait sits beside the `ax-intelligence` provider abstraction rather than duplicating it.

## ADR-005: Consolidation through confirmation, not automatic truth

- **Context:** `ax_memory::brain::consolidate` is a deliberate no-op; durable decisions come only from human confirmation (P01-F103).
- **Proposal:** P06 consolidation writes **derived** records into a separate store with lineage. A derived record becomes training-eligible only if its sources are confirmed memories, approved specs/plans or verified code relationships. New durable memories still go through `candidate` → `confirm_memory`. Existing behaviour is unchanged.

## ADR-006: Model registry extends `ax-neural`

- **Context:** `neural_model` already has register/promote/rollback/checksum (P01-F102).
- **Proposal:** P09 extends it with a project id, spec 5.3 lifecycle states, base-model revision, adapter checksum, dataset manifest hash, approval identity and revocation. No second registry. Neural config forces `automatic_training=false` (F107); learned-memory keys get their own section with documented precedence: neither can enable the other.

## ADR-007: Configuration format

- **Proposal:** JSON keys in `ax.json` / `~/.ax/config.json` (camelCase, `schemaVersion`), where the machine decides and the project may only restrict. This is the existing orchestration and ax-intelligence D6 pattern (P01-F108). The TOML in spec 6.2 is read as logical, not literal (the spec itself says so).

## ADR-008: Portable project identity

- **Context:** `usage.db` keys projects by canonical local path (P01-F106); a replication-level project id exists.
- **Proposal:** every learned-memory artifact, dataset and job is keyed by the replication project id, with the local path as an alias only. This needs a verified mapping in P02.

## ADR-009: Training method and reference reuse

- **Context:** MeMo's main method is full SFT; LoRA was weaker in its ablation (F402). Evidence exists only at 1–1.5B and 14B (F403). The code is CUDA-only (F404). Released data and checkpoints have no licence (F406). Evaluation used paid remote judges (F407).
- **Proposal:** re-implement for AX's runtimes. Where MeMo source is reused or adapted, keep its MIT notice and attribute it. The paper (CC BY 4.0) is cited. No Glow-AI artifacts. Base models only with verified licences (Gemma/LFM excluded until reviewed). The P08 prototype compares LoRA against full SFT at 1.5B on the same held-out set, because LoRA is the spec's assumption, not the reference result. Local judging only, unless the owner authorises a remote judge. Who runs the multi-turn query protocol is decided in P10 design (F408); proposed answer: the AX router, never the executive agent, so external agents stay unchanged.

## ADR-010: Customer seeds vs ax-repo governance

- **Context:** ax-repo-specific CRITICAL rules ship in the customer catalog under `--profile full` (P01-F308). IDE bootstrap writes every vendor surface regardless of the picker (F301). CLI-only mode overwrites whole files (F302).
- **Proposal:** add an `audience: internal | customer` frontmatter key. The catalog build excludes `internal`. Governance from this spec (P03.F) is `internal` unless a project opts in. Vendor writes follow the IDE selection. Whole-file overwrites are replaced by managed blocks with a version and hash.

## Threat model (STRIDE, scoped to the target architecture)

| # | Asset / flow | Threat | Existing control | Gap → phase |
|---|---|---|---|---|
| T1 | Derived knowledge across users of one project | Information disclosure: a derived record leaks a source the requester cannot read | Per-project DB file isolation | No per-record ACL (P01-F105) → P06.F, P14.A |
| T2 | Training data leaving the machine | Disclosure / silent transfer | ax-intelligence privacy gate (unmerged); reasoning offload has a redaction gap (ax-intelligence audit S1) | External training off by default; fail-closed classification → P06.F, P14.B |
| T3 | Source text in datasets | Prompt injection: instructions in sources become training targets or runtime instructions | None specific | Treat source as data; injection fixtures → P07.E, P10.G, P14.H |
| T4 | Model artifacts | Tampering: an executable payload (pickle) or a corrupted adapter | `neural_model` checksum | Safe formats only (safetensors/GGUF); integrity → P09.C, P14.C |
| T5 | Deleted source | Repudiation / retention: knowledge persists in weights | None | Lineage-based revocation and retrain → P14.G |
| T6 | Replicas | Revoked model or knowledge kept on a disconnected replica | Table whitelists; 8 MiB snapshot cap | Lease/revocation on reconnect → P14.E |
| T7 | Transports | Elevation: denied operation retried over another transport; hidden local tools callable | Offline chain stops on denial; remote tiers enforced | Local discovery ≠ authorisation (F208); per-transport auth parity → P04, P12 |
| T8 | ax-web REST | Spoofing: unauthenticated admin when exposed | Host guard; opt-in login | Old ax, not extended; new REST requires bearer (ADR-003) |
| T9 | Learned answers | Spoofing of evidence: fabricated citation IDs | None | Verify every cited ID against the source store → P10.F |
| T10 | Training jobs | Denial of service: training starves interactive ax | None | Resource limits, idle-only, never in preflight → P08.F, P11.D |
| T12 | Offline queue `.ax/offline/pending/*.json` | Spoofing/tampering: forged or edited events, spoofed `source.agent`, replayed event ids; remote `ax_offline import` by any `ax:write` principal | Duplicate detection by event id; ready-marker protocol | Authenticate origin where possible; apply current permissions and revocation at import, not at capture; admin scope for remote import → P04.F/G, P14.F (P01-F801) |
| T13 | Instruction channel (seeded rules/skills, `ax_policy_capture`, shared policy packs, catalog) | Tampering/elevation: injected CRITICAL instructions reach every agent of a project or of every user of a pack | Capture asks the user; `share:write` scope remotely | Signed/hashed managed blocks; provenance on captured rules; review before a shared pack is applied; learned memory never writes policy → P03, P05.F, P14.A (P01-F802) |
| T14 | Credentials: daemon token file, ax-admin's server-held remote token, REST instructions | Disclosure | Loopback daemon token; keyring in ax-admin | File permissions audit; seeded REST instructions name an env var or keyring, never a value → P03.E, P14.C (P01-F803) |
| T15 | Remote `ax:context` tier mutating `ax_session`/`ax_durable`/`ax_stash` | Elevation: a read scope writes chat state | Per-project grants | Review the tier table in the ADR-001 registry → P02.B (P01-F803) |
| T16 | Learned output reaching `ax_guard` or policy | Elevation: an advisory model decides a policy | None needed today | The router never passes learned output to guard/policy evaluation; test in P10.G (P01-F803) |
| T11 | Build supply chain | `ort download-binaries` at build time | Feature off in shipped builds | Never enable it in slim (F111) → P16.C |

## Findings

| ID | Finding | Proposed class | Blocking |
|---|---|---|---|
| P01-F601 | ADR-000 needs an owner decision before P02 can be planned without duplication. | P1 | Yes, P02+ |
| P01-F602 | Every ADR is PROPOSED; none is approved. | P2 | Yes, for VERIFIED of P01-AC05 ("interface ownership clear") |

## ADR-000 outcome: integration P02-I (2026-12-06)

Applied in the merge of `891c8200` into the writing branch ([plan](../plans/P02-I-integration-plan.md)).

- **D11 job runner: kept, re-driven.** `jobs.rs` and `runner.rs` stay. The per-server 60 s loop in `remote/server.rs` is removed. One `IntelligenceLoop` per host is started from `ax_mcp::orchestration_host::Services`, so it now runs under both `ax mcp remote serve` and `ax server run`, and it stops through the same `Stopper`. A Replica (by `ax_orchestrator::service::replication_role`), or a machine whose role cannot be read, runs no intelligence jobs. That is the orchestration supervisor's rule, on top of the runner's own node-file check. Follow-up (P04): intelligence job kinds become non-agent orchestrator jobs.
- **D4 `~/.ax/intelligence.db`: kept.** It resolves through `ax_utils::paths::home_dir()` (`AX_HOME_DIR`), the same as `~/.ax/global.db`. No change was needed.
- **Learning: kept as settings-profile versioning plus the human-approved promotion gate.** The test `adr_006_no_intelligence_table_records_a_model_artifact` (`crates/ax-intelligence/tests/storage.rs`) forbids model, adapter or weight columns. Model lifecycle stays in `ax-neural` (ADR-006).
- **D5 feature defaults: kept.** The ax-intelligence spec (approved 2026-11-29) puts `intelligence` in the slim build, the slim Dockerfile, the release headless build and the CI headless check, with a CI check without it. It is off at run time until enabled.
- **Crate version** aligned to the workspace (`2026.3.0`).
