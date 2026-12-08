# P14 plan: Security, replication and model revocation (model-free parts; model-specific parts deferred)

Status: APPROVED with owner answers (OD-37, all recommendations taken). Implemented and audited without a build (OD-33).

Spec: rev 1.1, P14.A–H, the critical deletion contract and the P14 acceptance criteria; §0.1 (no silent transfer, isolation during training, storage, retrieval, replication, logs and revocation; preserve ordinary systems); §2 (learned answers are hypotheses, inaccessible sources are never returned); §3 ("protect the offline queue and apply current access/revocation policy on sync"); §5.1 (source permissions and invalidation apply to every derived record); §5.3 (recheck permissions and source validity before use; rollback never reactivates revoked knowledge); §6.2 (`[learned_memory.replication]` `sync_manifests`, `sync_model_artifacts = false`); §6.3 (protected storage, atomic writes, retention); §7 (zero cross-project leakage, no retrieval of revoked test knowledge).

Owner decisions:
- OD-26: the feasibility gate is `not_measured`. Every P14 part that needs a learned model, a model artifact that can only come from real training, or measured feasibility is deferred. No model is downloaded, trained, approved, activated or synchronised.
- OD-14: a write grant may call remote `ax_offline` `status` and `import`; the control is the import-time permission re-check (T12).
- OD-30 answer 3: the verified mapping between replication id and checkout (ADR-008) was left to P14.D/F. This plan answers it (decision 6).
- OD-31: the remote host enforces a project's `transports` setting.
- OD-33: P14 is planned, implemented and audited by reading only. Its status stays "implemented, audited, not built" until the one combined P13–P15 boundary build.
- OD-34: the disk rule applies to that build.
- OD-35 and OD-36: the admin grant may set project restrictions only; machine-wide switches change only with `ax settings set` on the server. P14 adds no remote machine-wide write.

ADRs:
- 002: error taxonomy (`prohibited`, `unauthorised`, `not_found`, `unsupported`)
- 003: REST is the generic route over the remote MCP pipeline
- 004: learned memory is advisory
- 006: the model registry extends `ax-neural` (P09, deferred)
- 007: machine decides, project restricts
- 008: portable project identity
- 009: safe adapter formats only, no Glow-AI artifacts

Threats (`adr/P01-G-adrs-and-threat-model.md:89–108`): T1 (derived knowledge across users), T2 (training data leaving the machine), T3 (source text as instructions), T4 (artifact tampering), T5 (deleted source kept in weights), T6 (revoked knowledge kept on a disconnected replica), T7 (transport switch after denial), T12 (offline queue), T14 (credentials).

Auditors: independent security, integration, regression, and an independent specification validator (L5 under OD-03).

Input: `bf922381` (P13-C01 and C02 recorded; P13 still IN_PROGRESS in `execution/state.json`). Date 2026-12-08.

## Scope under OD-26

| Step | In this phase | Deferred (reason) |
|---|---|---|
| P14.A permission boundaries | Prove "a derived record is never more visible than its sources" on every surface (CLI, local MCP, remote MCP, REST, the ax-admin proxy). Close the two replication paths that let peer data into this node's verified knowledge (findings F01, F02). Keep owner-only records fail closed (owner question 11). Admin operations keep the P13 checks | Model and inference boundaries (P09/P10: no model exists) |
| P14.B eligibility, consent, transfer | An inventory of every path by which project data or derived data can leave the process, each with its control and a test: `may_transfer` (always denied), the trainer subprocess (trusted local code, documented), replication tables and logs (no statement text reaches them), remote answers (authorised reads), ax-intelligence (no dependency on ax-knowledge). Eligibility stays as P06 decision 7 (`classify.rs:157–166`) | External training and inference (closed by design; no consent switch is built, owner question 12) |
| P14.C storage, integrity, formats, loading | `secure_delete` on the learned-memory SQLite stores (F06); content check of adapter artifacts against the declared format (F07); a test of the 0700/0600 modes of every learned-memory file | Encryption at rest (owner question 10); secure loading for inference and base-model content hashes (P09: no loader exists, P08 carried F12) |
| P14.D replication | The verified replication-id ↔ checkout binding (OD-30 answer 3, decision 6). Ordinary replication keeps its wire format, protocol 3 and file set | Manifest and model artifact sync: the knowledge store, reflections and datasets are never replicated by design (T2), and no model artifact may exist. Recorded as a deferred section in the registry |
| P14.E replica policy | Revoked nodes' retained contributions leave the published merge (F03, owner question 3). A lease for replica-origin sources in learned memory: after the lease, or once the primary refuses this node, derived records from those sources are invalidated (decision 5). Training is refused on a Replica (owner question 7) | Hardware, runtime and base-model compatibility of replicas (P09: no model to load) |
| P14.F offline | Proof that offline imports keep session, turn and event identity in knowledge lineage (memory id = event id), that import-time policy holds, and that one event imported on two nodes yields one verified record (F10) | Nothing model-specific |
| P14.G deletion and revocation | Read-time source re-check (F05); `affected` (lineage: records, reflections, datasets, draft adapters for a source) and `sweep` (consolidate, dataset revocation, adapter revocation markers, retention purge); reply-cache cleanup on memory purge (owner question 9); honest documentation of residual risks, backups and disconnected replicas | Revocation of trained models and retraining of clean replacements (no real trainer, OD-26); cross-node deletion propagation (protocol change, owner question 4) |
| P14.H boundary tests | Cross-project and cross-principal leakage, grant and node revocation, prompt injection through replication and offline, transfer denial, corrupted and mislabelled artifacts, partitions (disconnected and refused replica), deleted knowledge | Model-specific cases: learned answers about deleted knowledge, model rollback, inference after revocation. Recorded NOT_APPLICABLE with the OD-26 reason |

Plumbing with stubs, as P08 did with its stub trainer:
- The stub trainer (`crates/ax-training`, P08) produces draft adapters, so the adapter content check and the revocation marker are built and tested on real draft manifests.
- The lease and the binding are built on the existing node status, without a learned model.
- `sweep` runs the whole model-free part of the deletion contract. Its model step reports `deferred (OD-26)` and does nothing.

## Does P14 need changes to `crates/ax-web` or `crates/ax-desktop-client`?

No. Nothing in scope writes, moves or deletes a file there.

Evidence:
- **Ownership.** The replication code P14 changes is in `crates/ax-cli/src/server_*.rs` (the `replication` feature) and the learned layer is in `ax-knowledge` and `ax-training`. ax-web reaches replication only through `ax-replication-setup` (`setup`, `credentials`, `server_config`, `server_discovery`, `server_node_credential`) and two `ax_db::replication` helpers (`valid_id`, `is_replica`, `crates/ax-web/src/{queries.rs:156,lib.rs:413}`). P14 changes neither.
- **The ADR boundary.** `adr/P01-G-adrs-and-threat-model.md:14` gives old ax "nothing new"; ADR-003 keeps ax-web `/api/*` unextended (T8).
- **The repository rule.** `.agents/rules/slim-ax-only.mdc` forbids writing old ax.
- **No learned surface there.** P13 found no learned-memory or seeding surface in ax-web or ax-desktop-client (`plans/P13-plan.md:54`), and P13 left them unchanged.

The one coupling is compilation. ax-web depends on `ax-db`, `ax-global-db`, `ax-memory`, `ax-usage`, `ax-mcp` (with `replication`) and `ax-replication-setup` (`crates/ax-web/Cargo.toml:23–46`), and the default build compiles it. Rule for every round: changes to the public API of those crates are additive only (new functions, modules, enum-free fields with serde defaults). `ServerConfig` (`deny_unknown_fields`, `ax-replication-setup/src/server_config.rs:26–34`) is not changed. The combined build's default check proves this.

No owner question is needed for this point.

## Facts this plan rests on

- **Two replication systems, one feature.**
  - Node replication (`ax server`, ax-cli `replication` feature, `crates/ax-cli/Cargo.toml:16–19`; in the slim build and in CI's `--features ax-cli/replication`, `.github/workflows/ci.yml:86`):
    - a signed snapshot of memories, rules and skills plus `state/datasets.json` (`server_snapshot.rs:16–22, 113–150`, protocol 3, exactly 4 files);
    - content-addressed graph and history datasets projected into the project `ax.db` under `ax-replica/<origin>/` ids (`ax-db/src/replication.rs:16–30, 833–893`);
    - usage history (call log, caches, working context, sessions) under `replica_*` ids (`ax-usage/src/replication.rs:14–33`);
    - the verbose MCP logs (`ax-db/src/replication.rs:301–328`).
  - The remote MCP host (`ax mcp remote serve`) has its own project table, `projects[{id, root, subjects, …}]` (`ax-mcp/src/remote/config.rs:67–76`). Its id reaches recall routing as `__axHostProjectId` (`tools.rs:3369–3382`; `ax-memory/src/provider/route.rs:48–69`).
  - The node config has `projects[{id, path, token_env}]` (`server_config.rs:17–24`). Nothing checks that a host project id and a node project id name the same checkout.
- **The learned layer is not replicated.**
  - Knowledge, reflections, datasets and jobs live under `~/.ax/learned-memory/<key>/` (`ax-knowledge/src/service.rs:137–158`), outside every replicated table and log list.
  - Directories are 0700 and files 0600 (`store.rs:122–139`, `reflection/store.rs:81–99`, `ax-training/src/jobs/store.rs:94–112`).
  - `may_transfer` denies every purpose (`transfer.rs:37–56`). The engine asserts it (`classify.rs:168–181`).
- **Learned answers hold counts, not statements.** The `text` of every `ax_learned_memory` answer is counts and ids (`tools.rs:7213–7255`, and the dataset and training texts after it). The call log keeps up to 4,096 bytes of that text (`ax-usage/src/savings.rs:25`; `ax-mcp/src/server.rs:680–690, 790–822`), the verbose log a short preview (`verbose.rs:142–155`), and the reply cache the same text (`server.rs:713`). So none of them, and nothing they replicate, holds a statement. Statements travel only in the structured answer to an authorised reader.
- **Knowledge keys and identity.**
  - Knowledge is always keyed by the per-database offline identity: `consolidate_in` passes `None` as the replication id (`service.rs:520`), and the module says the replication id "is not resolvable for a local checkout yet" (`service.rs:51–58`; `project.rs:1–12`).
  - The offline identity is in `project_metadata` (`service.rs:130–133`). That table is replicated, but under `ax-replica/<origin>/` keys (`ax-db/src/replication.rs:456–465, 678–696`), so a peer's identity never collides with the local one.
- **Who reads what.**
  - Remote reads of `ax_learned_memory` need any project grant (`server.rs:915–917`); a client token needs `memory:read` (`server.rs:2296–2297`). Admin actions need the admin grant (`tools.rs:7078–7088`).
  - A derived record's access is the intersection of its sources' (`model.rs:242–283`). Private sources have no author on any write path, so such records are readable by nobody (`service.rs:70–80`). Sources themselves have no intra-project ACL: recall shows private memories to every reader of the project. So derived records are stricter than their sources.
  - A local agent that reads learned memory over stdio MCP is the reader. What it sends to its own model vendor is outside ax, exactly as for `ax_recall`.
- **Memory sources and trust.**
  - `memory_authority` makes a memory authoritative only when `status` is `active`, `trust_level` is `trusted`, `trust_level_for(source, kind)` is `trusted` and it is not instruction-like (`sources/memory.rs:169–183`).
  - `trust_level_for` calls every source trusted except `foreign`, `import` and `blossom`, and doc or git kinds (`ax-memory/src/provenance.rs:4–17`).
- **Replica memory projection** (`ax server sync`, opt-in apply, `server_replica.rs:408–470`):
  - The snapshot carries `MemoryRow` (`ax-memory/src/types.rs:39–59`: no `status`, `trust_level`, `instruction_like` or `author`), read with `ax_memory::store::list` (`server_snapshot.rs:225`).
  - Apply inserts `kind, title, body, tags, files, confidence, source, created_at, updated_at, embedding, enabled, tier, id` (`server_apply.rs:68–71`) with `source = "ax-replica:<cluster>:<project>:<primary>"` (`:128–150`). The other columns take their defaults: `status 'active'`, `author ''`, `trust_level 'trusted'`, `instruction_like 0` (`ax-db/src/migrations.rs:380, 601–604`).
  - "Absence is not an authenticated deletion" (`server_apply.rs:213–218`). The primary keeps "every record a node ever sent", with the last value of absent records (`server_exchange.rs:1–5`).
- **Node revocation.** `revoke_node` and `revoke_node_project` set `revoked_at` (`ax-global-db/src/access.rs:1075–1090, 1248–1268`). Data routes then answer 401 (`server_http.rs:176–212`). The replica records the attempt as `failed` and keeps every staged and applied record (`server_replica.rs:203–250, 288–297`). `publish` merges every retained contribution of the project with no check of the contributing node's current access (`server_exchange.rs:346`).
- **Deletion.**
  - Purge writes a tombstone (`ax-memory/src/store.rs:2135–2160`); the memory source skips tombstoned ids (`sources/memory.rs:66–80`); offline import refuses them (`ax-memory/src/offline.rs:885`).
  - Derived records are invalidated only inside a consolidation run (`engine/invalidate.rs:1–25`). `show` and `list` read the store and do not re-check sources (`service.rs:679–724, 776–800`).
  - Datasets are revoked, and their item files deleted, at the next build (`dataset/regenerate.rs:420–480`; `docs/LEARNED_MEMORY.md:470–500`). `regenerate` and `delete_revoked_items` are public.
  - Draft adapters have one state, `draft` (`ax-training/src/package.rs:63–69`). Nothing links a revoked dataset to the adapters trained on it.
  - Staged trainer inputs are deleted when a job ends (`runner/dataset.rs:281`).
- **Artifacts.** The adapter format is the trainer's declaration, checked against `safetensors | gguf | mlx` (`package.rs:29–31, 57–61, 378–383`). Checksums and sizes are verified on read (`package.rs:26–28`). No code loads an adapter.
- **External paths.** External training is refused in config and at run time (`ax-training/src/config.rs:302–311, 378`; `service.rs:535`; `runner/mod.rs:476`). ax-intelligence, the only external-provider gateway, does not depend on ax-knowledge or ax-training (`crates/ax-intelligence/Cargo.toml`).
- **Orchestration (main merge).** A Replica executes no orchestration runs: `require_primary` reads `local_replication_status.role` and fails closed when it cannot (`ax-orchestrator/src/service.rs:261–290`). The same role is available to ax-mcp and ax-cli through `ax_global_db::access::local_replication_status` (`access.rs:1368–1382`). Agent runs (`AX_RUN_ID`) are already refused learned switches (P13 decision 1). ax-training has no replica check.
- **Offline.** Event identity, deduplication by event id, import-time permission re-checks and destructive-event conflicts exist (`ax-memory/src/offline.rs:1–45`). An offline memory's id is its event id, so knowledge lineage (`memory:<id>`) keeps it. A replica copy of that memory gets `replica:<hash>` (`server_apply.rs:437–442`).
- **Admin log.** `LEARNED_MEMORY_AUDITED` lists the six audited admin actions (`ax-mcp/src/admin_tool.rs:56–64`). A new admin action must be added there.

## Findings in the existing code

Graded as in earlier audits. VERIFIED means traced in code with file:line; SUSPECTED means a test must settle it. Each one is fixed in the round named, or decided by an owner question.

| ID | Sev | Status | Finding | Round |
|---|---|---|---|---|
| P14-F01 | P2 | VERIFIED | **Trust elevation through replica memory projection.** The snapshot carries no `status`, `trust_level`, `instruction_like` or `author` (`types.rs:39–59`). Apply leaves the defaults (`server_apply.rs:68–71`; `migrations.rs:380, 601–604`), and the new source `ax-replica:…` is trusted (`provenance.rs:4–17`). A peer's `candidate`, `rejected`, `foreign`-sourced or untrusted memory becomes `active` and `trusted` on the replica. The memory source then treats it as authoritative (`sources/memory.rs:169–183`), so it yields verified, training-eligible knowledge. The text detector still catches instruction-like text, but a stored `instruction_like` flag is lost. The same loss makes rejected memories active in ordinary recall on the replica (owner question 1). | R02 (learned side) |
| P14-F02 | P3 | VERIFIED | **Peer graphs become verified knowledge.** Projected peer graphs land in the local `nodes`/`edges` tables under `ax-replica/<origin>/` (`ax-db/src/replication.rs:840, 874–888`). The graph source reads every edge with no filter (`sources/graph.rs:85–110`) and marks each authoritative (`:30, 295`). Another node's code, possibly another branch, becomes verified, training-eligible knowledge about this checkout. | R02 |
| P14-F03 | P3 | VERIFIED | **Revocation does not reach retained contributions.** After `revoke_node` or `revoke_node_project`, `publish` still merges that node's earlier contributions (`server_exchange.rs:346`) and serves them to every live replica. | R06 |
| P14-F04 | P3 | VERIFIED | **Deletion does not propagate between nodes.** Absence is not deletion on either side (`server_apply.rs:213–218`; `server_exchange.rs:1–5`). A memory purged on the primary stays in the merged snapshot and on every replica, and so does knowledge derived from it there. Changing this changes ordinary replication's protocol. | owner question 4; R09 docs |
| P14-F05 | P3 | VERIFIED | **No read-time source re-check.** A purged or deleted memory's derived statement stays readable through `show`, `list` and `dataset_show` until the next `consolidate` (`service.rs:679–724`; `engine/invalidate.rs:1–25`). Spec §5.3 asks to "recheck permissions/source validity before use". | R04 |
| P14-F06 | P4 | VERIFIED | **No `secure_delete`.** No learned-memory store sets `PRAGMA secure_delete` (no match in `ax-knowledge`, `ax-training` or `ax-memory`). Statements dropped by invalidation, quarantine or retention can stay in free pages and the WAL. | R03, R05 |
| P14-F07 | P4 | VERIFIED | **Adapter format is declared, not checked.** A trainer that reports `safetensors` for a pickle passes (`package.rs:378–383`). Latent: nothing loads an adapter. | R05 |
| P14-F08 | P4 | VERIFIED | **Draft adapters outlive their dataset.** A revoked dataset leaves its draft adapters unmarked (`package.rs:63–69`; no reference from ax-knowledge to ax-training). Latent: no loader. | R05 |
| P14-F09 | P4 | VERIFIED | **No verified replication binding.** Knowledge never sees a replication id (`service.rs:520`). Host project ids and node project ids are unrelated tables. OD-30 answer 3 left this open. | R01, R02, R06 |
| P14-F10 | P4 | SUSPECTED | **Offline duplicates across nodes.** One offline event imported on two nodes gives a native memory (id = event id) and a `replica:<hash>` copy of it (`server_apply.rs:437–442`). That can give two derived records of one fact. | R02, settled by an R09 test |
| P14-F11 | P4 | VERIFIED | **Purge leaves reply caches.** `purge_memory` (`ax-memory/src/store.rs:2135`) does not touch `mcp_context_cache` or `mcp_reuse_cache`, which hold the reply text that quoted the memory and are replicated (`ax-usage/src/replication.rs:14–33`). The call-log preview (4,096 bytes) and the verbose log keep it until their retention. | R08 (owner question 9) |
| P14-F12 | P5 | VERIFIED | `Dataset.neural` (`ax-db/src/replication.rs:54–56`) is never filled. Not a defect; noted because P14.D must not reuse it for learned artifacts (decision 7). | none |

Checked and holding (no finding): the knowledge store, reflections, datasets and jobs are in no replicated table or log; no learned answer's `text` holds a statement; `may_transfer` denies every purpose; external training is refused twice; ax-intelligence cannot read learned data; owner-only records fail closed; file modes are 0700/0600 on Unix; the remote learned-memory gates match the registry.

## Decisions (within the spec and OD-26)

1. **Replica-origin sources never verify (F01, F02; P14.A, B).** In `ax-knowledge` only, without changing ordinary replication:
   - A memory whose id starts with `replica:` or whose source starts with `ax-replica:` is at most `Unverified` (owner question 1). It can still become a record, labelled unverified, but never training-eligible.
   - The graph source ignores every edge whose source or target id starts with `ax-replica/` (owner question 2).
   - The session source keeps its `AgentClaim` authority (never verified), so replicated turns need no change.
2. **Revoked nodes leave the merge (F03; P14.E).** `publish` excludes the retained contributions of any node whose project access is revoked or whose node is revoked. The rows stay in `ax_node_contributions`, so a re-grant restores them (owner question 3). The primary's own contributions are never excluded. New additive reader: `ax_global_db::access::revoked_nodes_for_project(pool, project_id) -> Vec<String>`.
3. **Read-time source re-check (F05; P14.G).** `show`, `list` and `dataset_show` check every source id of a record they return against the project `ax.db`: a missing or tombstoned memory, a missing spec or plan revision, or a vanished graph edge. A record that fails is returned without its statement and with `status: invalidated` and `reason: source_missing` in the answer. The store is not written; the next `consolidate` or `sweep` writes it. `list` counts such records in a new `stale_sources` count. One indexed lookup per source of each returned record.
4. **`affected` and `sweep` (P14.G; deletion contract steps 1–4).** Two new `ax_learned_memory` actions, both admin, both registry entries first:
   - `affected` (read, admin): for one `sourceId` (`memory:<id>`, `spec_revision:<id>`, …), the ids of the records, reflections, datasets and draft adapters that depend on it. Ids only, never text. Admin only, because ids of owner-only records would disclose their existence.
   - `sweep` (write, admin, `dryRun`): in one project run lock, `consolidate`, then `regenerate` and `delete_revoked_items` (dataset revocation without building), then adapter revocation markers (decision 9), then the store retention purge, then `VACUUM` on the knowledge and reflection stores. The answer holds counts per step and `model: deferred (OD-26)`. CLI: `ax learned-memory affected <source-id>` and `ax learned-memory sweep [--dry-run]`. REST by the generic route. `sweep` joins `LEARNED_MEMORY_AUDITED`.
5. **Replica lease (P14.E; T6).** Replica-origin sources (decision 1) count as present in learned memory only while the node's binding (decision 6) says:
   - the last successful sync is younger than `learnedMemory.replication.leaseDays` (machine; default 30; a project may only shorten it, ADR-007); and
   - the primary did not refuse this node (HTTP 401 or 403) after that success.
   Otherwise the next run detaches them with a new reason, `source_revoked`, and the records invalidate as for a deleted source. Ordinary replicated memories, graphs and logs stay as they are (AC "ordinary replication preserved"); `status` shows the lease state and a warning. A node with no binding has no replica-origin sources to judge, so the lease does not apply.
6. **Verified replication binding (F09; P14.D/F; OD-30 answer 3).** A new ad-hoc table `ax_replica_binding` in the project `ax.db`, as the existing `ax_replica_*` ledgers are (no migration, not in the replicated table lists):
   - columns `cluster_id, project_id, node_id, role, offline_identity, canonical_root, bound_at_ms, last_success_ms, refused_at_ms`;
   - written only by the node process (`ax server sync`, `ax server run`/`publish`) from its validated `ServerConfig`, never from caller input; `refused_at_ms` is set on a 401 or 403 from the primary and cleared on the next success;
   - read by `ax-knowledge`, which accepts it only while `offline_identity` and `canonical_root` equal the current ones (a moved or copied checkout is unbound until the next sync binds it again);
   - the knowledge key stays the offline identity. The binding is recorded as an alias in the store manifest and in `status` (`replication: {cluster, project, role, lease}`), with a warning when the remote host's project id differs from the bound id (owner question 6).
   The contract (table, columns, read and write helpers) is one new module, `crates/ax-db/src/replication_binding.rs`, shared by the writer (ax-cli) and the reader (ax-knowledge).
7. **No learned artifact sync (P14.D).** `sync_manifests` and `sync_model_artifacts` are not built: nothing in the learned layer may be replicated (T2), and no model artifact may exist (OD-26). `DEFERRED_SECTIONS` gains `learned_artifact_replication` (step P14.D, reason "needs a registered model (P09) and measured feasibility (OD-26)"), so AX Admin and discovery show it as deferred. `Dataset.neural` is not reused.
8. **Storage hardening (F06; P14.C).** `PRAGMA secure_delete = ON` on every connection of the knowledge, reflection and training job stores. `sweep` ends with `VACUUM` so dropped pages are rewritten. A test walks a populated learned-memory root and asserts 0700 directories and 0600 files (Unix). Windows relies on the user profile ACL; documented. Encryption at rest is not built (owner question 10).
9. **Adapter integrity and revocation (F07, F08; P14.C, G).** In `ax-training/src/package.rs`:
   - `check_artifact_content(path, format)`: `safetensors` must start with an 8-byte little-endian header length followed by a JSON object that parses; `gguf` must start with the bytes `GGUF`; an `mlx` directory may hold only `*.safetensors` (each passing the same check) and `*.json`. Any file starting with a pickle opcode (`0x80` protocol byte) or a zip header (`PK\x03\x04`) is refused. Packaging calls it before the manifest is written; the job fails as `packaging_failed`.
   - `revocation.json`, written once beside `adapter.json` (the write-once manifest is untouched): `{adapter_id, reason: "dataset_revoked", dataset_version, revoked_at_ms}`. `read_adapter_manifest` refuses a revoked adapter with `revoked`. `sweep` writes markers for every draft adapter whose dataset is revoked.
10. **Training is refused on a Replica (P14.E; owner question 7).** `train` (and `train` with `dryRun`) answers `prohibited` ("this node is a Replica") when `local_replication_status.role` is `replica`, and when the role cannot be read (fail closed, as `require_primary`). The check sits in the surfaces (ax-mcp, ax-cli), which already open the global DB; `ax_training::service::refuse_on_replica(role: Option<&str>) -> Result<()>` is the pure rule. `consolidate`, `dataset_build` and reads stay allowed on a Replica: they work on this node's own store.
11. **Reply caches on purge (F11; owner question 9).** When a memory is purged (`ax_memory_manage purge`, `ax memory purge`), the project's rows in `mcp_context_cache` and `mcp_reuse_cache` are deleted (caches only; a miss costs a recomputation). Call-log previews and verbose logs keep their retention; the docs say so.
12. **No new consent switch (P14.B; owner question 12).** Every external transfer stays closed. The transfer inventory becomes a test table (R09) and a docs section, so a later phase that opens a path must change a test and the docs.
13. **Documentation (AC "deletion limitations documented honestly").** `docs/LEARNED_MEMORY.md` gains "Deletion and revocation" (what `sweep` does, what the read-time check hides, that weights are not erased because none exist yet and what P09 must add, backups: the knowledge store is in no ax backup, memory backups keep purged memories until rotated, logs keep previews until their retention), "Replication" (binding, lease, replica-origin sources unverified, deletion not propagated between nodes, revoked nodes leave the merge) and an updated "Limitations". The approved replication specs under `docs/specs/` are not changed.

## Owner questions

1. Replica-origin memories in learned memory (F01)?
   - Recommended: at most `Unverified` in `ax-knowledge` (decision 1). Ordinary replication of `status` and `trust_level` (rejected memories becoming active in recall on replicas) is a wire change to `MemoryRow` and protocol 3; record it as a follow-up for the replication spec, outside P14.
   - Alternatives: exclude replica-origin memories from learned memory entirely; or carry the four columns in protocol 4 now.
2. Peer graph edges (F02): exclude `ax-replica/*` edges from knowledge?
   - Recommended: yes. They describe another node's checkout.
3. Revoked nodes (F03): exclude their retained contributions from the merge, keeping the rows?
   - Recommended: yes (decision 2). Reversible by re-granting.
   - Alternative: delete the rows on revocation (irreversible).
4. Deletion between nodes (F04)?
   - Recommended: document it as a limitation in P14 and rely on the lease (decision 5) and on local purge. Authenticated tombstones need protocol 4 and both nodes upgraded; plan them with the replication spec.
   - Alternative: protocol 4 tombstones in P14 (larger scope, touches ordinary replication).
5. The lease: `learnedMemory.replication.leaseDays`, default 30, machine decides and project may shorten, applied to learned memory only, with immediate effect on a 401 or 403?
   - Recommended: yes. It is not a settings row in AX Admin in P14 (file only, shown in `status`), so the P13 row counts stay.
6. The binding (decision 6): keep the knowledge key as the offline identity with the replication id as a verified alias, or re-key stores by replication id now?
   - Recommended: alias now. Re-keying moves every store and gains nothing until models must match across nodes (P09). ADR-008's "keyed by the replication project id" is then met by the alias for lookups across nodes; say so in the ADR outcome note.
7. Training on a Replica?
   - Recommended: refused, fail closed when the role cannot be read (decision 10). Where models are produced is decided with P09 and model sync.
8. Read-time source re-check (decision 3)?
   - Recommended: yes. Cost: one indexed lookup per source of each returned record (at most 200 records per page).
9. Reply caches on purge (decision 11)?
   - Recommended: clear the project's context and reuse caches; leave logs to their retention and document it.
   - Alternative: document only.
10. Encryption at rest for the learned-memory root?
    - Recommended: not in P14. Rely on 0700/0600 modes and recommend full-disk encryption in the docs. Key management would be a new subsystem; spec says "where required", and no requirement names it.
11. Per-user access within a project (memory authors)?
    - Recommended: keep owner-only records fail closed (readable by nobody) and record no authors in P14. Sources have no intra-project ACL today, so derived records are already stricter than sources. Author recording touches every memory write path; leave it to a memory spec.
12. External transfer and consent?
    - Recommended: keep every path closed; no consent switch (decision 12).
13. `affected` (admin read) and `sweep` (admin write) on all three transports (decision 4)?
    - Recommended: yes. Alternative: CLI only, with a stated registry exception.
14. Adapter content check and revocation marker as plumbing on stub-trainer output (decision 9)?
    - Recommended: yes. They are cheap and the P09 loader will rely on them.
15. Combined OD-33 build: P14 additions (listed under "Audit plan")?
    - Recommended: yes to all.

## Rounds

| Round | Steps | Owner files | Content |
|---|---|---|---|
| P14-R01 | contracts | `crates/ax-capability/src/{actions.rs,deferred.rs,lib.rs}`; new `crates/ax-db/src/replication_binding.rs`; `crates/ax-db/src/lib.rs` (module line) | `LEARNED_MEMORY_ACTIONS` + `affected` (read, Admin) and `sweep` (write, Admin, CLI words); `DEFERRED_SECTIONS` + `learned_artifact_replication`; the binding contract of decision 6 (`ensure`, `write_success`, `write_refused`, `read`, `Binding`). Merged first: it fixes the names R02–R08 use |
| P14-R02 | A, E, F | `crates/ax-knowledge/src/sources/{memory.rs,graph.rs,adapters.rs}`; `project.rs`; `model.rs` (`InvalidationReason::SourceRevoked`); `config.rs` (`replication.leaseDays`); `lib.rs` | Decisions 1, 5 and the reader side of 6. F10: skip a replica memory whose ledger `remote_id` equals a native memory id |
| P14-R03 | C, G (stores) | `crates/ax-knowledge/src/{store.rs,store_tests.rs}`; `crates/ax-knowledge/src/reflection/store.rs` | `secure_delete`; `vacuum()`; lineage readers for `affected` (`records_by_source`, `reflections_citing`, `datasets_holding`), ids only |
| P14-R04 | A, G (service) | `crates/ax-knowledge/src/service.rs` | Decision 3 (read-time re-check in `show`, `list`, `dataset_show`); `affected_in`; `sweep_in` (decision 4, steps 1–3 and 5; the adapter step is a callback the surface passes, so ax-knowledge keeps no ax-training dependency); `status` adds the `replication` block |
| P14-R05 | C, E, G (training) | `crates/ax-training/src/{package.rs,service.rs,error.rs}`; `crates/ax-training/src/jobs/store.rs` | Decisions 9 and 10 (`check_artifact_content`, `revocation.json`, `read_adapter_manifest` refusal, `revoke_adapters_for(datasets)`, `refuse_on_replica`); `secure_delete` on `jobs.db`; stub-trainer fixtures for a mislabelled pickle and a valid safetensors |
| P14-R06 | D, E (replication) | `crates/ax-cli/src/{server_exchange.rs,server_replica.rs,server_http.rs}`; new `crates/ax-cli/src/server_binding.rs`; `crates/ax-cli/src/main.rs` (one `#[cfg(feature = "replication")] mod` line); `crates/ax-global-db/src/access.rs` (`revoked_nodes_for_project`) | Decision 2; the writer side of decision 6 (bind on every sync and publish; `refused_at_ms` on 401/403) |
| P14-R07 | A, E, G (surfaces) | `crates/ax-mcp/src/{tools.rs,tool_schemas.rs,admin_tool.rs}`; `crates/ax-cli/src/commands/learned_memory.rs` | `affected` and `sweep` on MCP, REST (generic route) and CLI; the adapter step of `sweep` wired to R05; replica refusal of `train` (decision 10); `LEARNED_MEMORY_READ_ACTIONS` unchanged (both new actions are admin); `sweep` in `LEARNED_MEMORY_AUDITED`; status text shows the lease |
| P14-R08 | G (caches) | `crates/ax-usage/src/{context_cache.rs,reuse_cache.rs}` (`clear_project_reply_caches`); the `purge` arm of `ax_memory_manage` in `crates/ax-mcp/src/tools.rs` (`:3287`); `crates/ax-cli/src/commands/memory.rs` (purge) | Decision 11, only if owner question 9 is yes |
| P14-R09 | H, docs | new tests listed below; `docs/LEARNED_MEMORY.md`; `docs/REST.md` (generated action list); `docs/PARITY.md` regenerated at the boundary only | Cross-crate scenarios and decision 13 |
| P14-R10 | audit | — | Read-only code audit (security, integration, regression) and spec validation (L5 under OD-03) at a recorded commit |
| boundary | — | — | None now (OD-33). Part of the combined P13–P15 build after the owner's yes |

Order and parallelism:
- **Wave 1:** R01 alone.
- **Wave 2:** R02, R03, R05 and R06 in parallel. Their files are disjoint:
  - ax-knowledge `sources/*`, `project.rs`, `model.rs`, `config.rs` and `lib.rs` are only in R02;
  - `store.rs`, `store_tests.rs` and `reflection/store.rs` are only in R03;
  - every ax-training file is only in R05;
  - every ax-cli `server_*` file, `main.rs` and `ax-global-db/src/access.rs` are only in R06.
  The semantic links are R01's names (actions, binding module) and the binding columns, which R01 fixes.
- **Wave 3:** R04 (after R02 and R03).
- **Wave 4:** R07 (after R04, R05 and R06).
- **Wave 5:** R08 (after R07: both touch `tools.rs`), skipped if owner question 9 is no.
- **Wave 6:** R09.
- **Then:** R10.

Each round ends with the §1.4 rebase checkpoint. Nothing in `crates/ax-web`, `crates/ax-desktop-client` or `.github/workflows` is touched. Neither `SPEC.md` nor `SPEC-AMENDMENTS.md` is changed, nor any approved spec under `docs/specs/`. No cargo, npm or other build runs (OD-33). Every public change in `ax-db`, `ax-global-db`, `ax-memory`, `ax-usage`, `ax-mcp` and `ax-replication-setup` is additive. The node snapshot (`Snapshot`, schema 3, four files), `Dataset`, `MemoryRow` and the `x-ax-replication-protocol: 3` header are not changed.

## Tests per round

Rust unit tests live in the file's `#[cfg(test)]` module unless a path is given.

| Round | Test (file) | Proves |
|---|---|---|
| R01 | `affected_and_sweep_are_admin_actions_with_cli_words`, `no_deferred_section_is_an_action_of_any_tool` (extended), `learned_artifact_replication_is_a_deferred_section` (`ax-capability`); `binding_round_trips_and_rejects_foreign_identity`, `binding_table_is_not_a_replicated_table` (asserts the name is in neither `TABLES` list) (`replication_binding.rs`) | AC06, AC07 |
| R02 | `replica_memory_is_never_authoritative`, `replica_memory_keeps_rejected_as_rejected_when_flagged`, `native_memory_authority_is_unchanged`, `peer_graph_edges_are_not_sources`, `local_graph_edges_still_are`, `replica_copy_of_a_native_offline_event_is_skipped` (`sources/{memory,graph}.rs`); `lease_expired_detaches_replica_sources_with_source_revoked`, `refused_binding_detaches_at_once`, `unbound_or_moved_checkout_ignores_the_binding`, `project_may_only_shorten_the_lease` (`project.rs`, `config.rs`) | AC01, AC04, AC05 |
| R03 | `secure_delete_is_on_for_every_store_connection`, `vacuum_after_purge_leaves_no_statement_bytes` (searches the file for a known statement), `records_by_source_returns_ids_only`, `reflections_citing_and_datasets_holding_follow_lineage` (`store_tests.rs`, `reflection/store.rs`) | AC01, AC03 |
| R04 | `show_hides_the_statement_of_a_purged_source_before_consolidate`, `list_counts_stale_sources_and_never_returns_their_text`, `dataset_show_hides_items_citing_a_deleted_source`, `affected_lists_records_reflections_datasets_and_adapters`, `sweep_dry_run_writes_nothing`, `sweep_revokes_datasets_and_reports_model_deferred`, `status_reports_binding_and_lease` (`service.rs`) | AC01, AC03, AC07 |
| R05 | `pickle_labelled_safetensors_is_refused`, `zip_payload_is_refused`, `gguf_needs_its_magic`, `mlx_dir_allows_only_safetensors_and_json`, `revoked_adapter_manifest_is_refused`, `revoke_adapters_for_marks_only_matching_datasets`, `replica_role_refuses_training_and_unknown_role_fails_closed`, `jobs_store_uses_secure_delete` (`package.rs`, `service.rs`, `jobs/store.rs`) | AC02, AC03 |
| R06 | `revoked_node_contributions_leave_the_merge`, `regranted_node_contributions_return`, `primary_contribution_is_never_excluded`, `sync_binds_the_project_with_identity_and_root`, `refused_sync_sets_refused_at_and_keeps_data`, `snapshot_wire_format_is_unchanged` (golden of a schema-3 snapshot's file set and header) (`server_exchange.rs`, `server_binding.rs`, `server_replica.rs`); `revoked_nodes_for_project_lists_both_kinds` (`ax-global-db/src/access.rs`) | AC04, AC06 |
| R07 | `affected_needs_admin_over_mcp_and_rest`, `sweep_writes_an_audit_row_with_counts_only`, `train_is_prohibited_on_a_replica_over_every_transport`, `learned_memory_text_never_holds_a_statement` (every action, against a fixture statement) (`tools.rs`, `admin_tool.rs`); `affected_and_sweep_json_shape`, `sweep_exit_codes` (`learned_memory.rs`) | AC01, AC02, AC03 |
| R08 | `purge_clears_project_reply_caches_only`, `other_projects_caches_survive` (`context_cache.rs`, `reuse_cache.rs`); `memory_purge_clears_reply_caches` (`tools.rs`) | AC07 |
| R09 | `crates/ax-knowledge/tests/p14_replication_sources.rs`: a projected peer graph and replica memories (one `candidate`, one `foreign`, one instruction-like) produce no verified or training-eligible record; lease expiry and refusal invalidate with `source_revoked`; the same offline event on two nodes gives one verified record. `crates/ax-knowledge/tests/p14_deletion.rs`: purge → read hides the statement → `sweep` invalidates, revokes the dataset, deletes items, marks the stub adapter → `affected` is empty afterwards; rollback of the knowledge store cannot reactivate an invalidated record (a re-run keeps it invalidated). `crates/ax-training/tests/p14_artifacts.rs`: stub trainer output that is mislabelled, truncated or tampered after packaging is refused; a project's adapter never validates against another project's dataset. `crates/ax-mcp/tests/p14_isolation.rs`: project B never reads project A's records, datasets or jobs over MCP, REST or the ax-admin proxy; an owner-only record is not found for every principal; a revoked client credential is refused on its next call (no cached grant); a denied action is denied the same way over REST (T7); `ax_logs`, the context cache and the call log of a session that read learned memory hold no statement. `crates/ax-mcp/tests/p14_transfer.rs`: one row per transfer path (decision 12) asserting its control. `crates/ax-cli/tests/p14_replication.rs` (`replication` feature): a primary and a replica in temp dirs; revoke the replica's project access → its contributions leave the published merge and its next sync records `refused_at_ms`; ordinary memories, rules and skills replicate byte-identically to before P14 | AC01–AC07 end to end |

## Acceptance mapping

| ID | P14 criterion | Plan |
|---|---|---|
| P14-AC01 | Isolation and revocation tests pass | Decisions 1, 3, 5; R02, R04, R07, R09 (`p14_isolation`, `p14_replication_sources`). Passing is not proof of absence (spec §7) |
| P14-AC02 | No unauthorised transmission | Decisions 7, 12; the transfer inventory test (`p14_transfer`); `learned_memory_text_never_holds_a_statement`; R05 replica refusal |
| P14-AC03 | Invalidated models inaccessible | No model exists (OD-26): NOT_APPLICABLE for models. Model-free analogue built and tested: invalidated records hold no text, revoked datasets hold no items, revoked draft adapters are refused on read (R03–R05, R09) |
| P14-AC04 | Replica recovery policy enforced | Decisions 2, 5, 10; R02, R06, R09 (`p14_replication`) |
| P14-AC05 | Offline duplicates prevented | Existing event-id deduplication (P04) plus decision 1's skip of replica copies of native events (F10); R02, R09 |
| P14-AC06 | Ordinary replication preserved | No wire, protocol or file-set change; additive public APIs; `snapshot_wire_format_is_unchanged` and the byte-identical replication scenario in R09; the default build compiles ax-web unchanged |
| P14-AC07 | Deletion limitations documented honestly | Decision 13; F04 recorded as a limitation (owner question 4); weights, backups, logs and disconnected replicas named |

Step-level criteria that need a learned model are recorded DEFERRED (OD-26), not PASS: model and inference permission boundaries (A), external provider use for training or inference (B), secure model loading and base-model hashes (C), model artifact sync (D), replica runtime and base-model compatibility (E), model revocation and clean retraining (G), and the model cases of H.

## Risks

1. **No build until the end (OD-33).** P14 adds Rust in seven crates on top of P13's unbuilt changes. Mitigations:
   - R01 fixes every shared name and the binding contract first;
   - every round lists the exact signatures it calls;
   - R10 checks call sites against definitions, and cfg gates with and without `replication`, `intelligence` and `orchestration`.
2. **Ordinary replication regression.** R06 changes the primary's merge. Mitigations: rows are never deleted; the primary's own contributions are never excluded; the wire-format golden and the R09 byte-identical scenario.
3. **ax-web compile coupling.** A non-additive change in `ax-db`, `ax-global-db`, `ax-mcp`, `ax-usage` or `ax-memory` breaks the default build. Mitigation: the additive-only rule, checked in R10 by listing every changed `pub` item.
4. **Upgrade effect of decision 1.** On a replica that already consolidated, replica-derived records drop to unverified, training-eligible counts fall, and the next dataset build revokes datasets that held them. This is the intended correction; the docs and the R09 scenario say so.
5. **Lease clocks.** `last_success_ms` and the lease use the replica's own clock. A wrong clock shortens or lengthens the lease. The lease is a policy bound, not a security proof; the immediate effect of 401/403 is the hard control.
6. **`sweep` holds the project lock** for a full consolidation plus revocation. It answers `busy` like `consolidate`; the docs advise running it after bulk purges.
7. **`secure_delete` and `VACUUM` cost.** Writes zero freed pages; `VACUUM` rewrites the file. Only `sweep` vacuums.
8. **Hot shared files.** `tools.rs` (10,719 lines) is in R07 and R08, in separate waves. `remote/server.rs` is not touched: the generic route and the admin grant already cover the two new actions.
9. **Scope creep into replication.** Tombstones, status columns in `MemoryRow` and cross-node deletion stay out (owner questions 1 and 4).
10. **P13 not closed.** P13 is IN_PROGRESS in `execution/state.json`. P14-R01 starts from the P13 head and R10 re-reads `tools.rs`, `admin_tool.rs` and the capability registry for interaction with P13 code.

## Audit plan (end of phase; no boundary build now, OD-33)

P14-R10 runs read-only at one recorded commit after R09 is integrated. Auditors write only their audit records under `execution/audits/`.

1. **Independent security auditor.**
   - Every finding F01–F11 is fixed as decided or recorded with its owner answer.
   - No path returns a derived statement to a caller who cannot read every source, on any transport (T1, T7).
   - Replica-origin and peer-graph data can never be verified or training-eligible (T3).
   - The binding is written only from server state and is rejected for a moved checkout.
   - The lease and refusal paths fail closed; a Replica cannot train; an unreadable role refuses.
   - The adapter check refuses pickle and zip payloads; revoked adapters are refused (T4).
   - No new transfer path; `may_transfer` still denies all (T2).
   - Answers of `affected` and `sweep` hold ids and counts only; audit rows hold no arguments (T14).
2. **Integration auditor.**
   - `affected` and `sweep` are registry entries with MCP schema, CLI clap words and the REST generic route in agreement.
   - Discovery shows `learned_artifact_replication` as deferred; no deferred operation is callable.
   - Generated instructions name the new actions and no deferred one.
   - The binding writer (ax-cli) and reader (ax-knowledge) use only `ax_db::replication_binding`.
3. **Regression reviewer.**
   - Snapshot schema 3, its four files, `Dataset`, `MemoryRow` and the protocol header are unchanged.
   - Every changed public item in crates ax-web depends on is additive.
   - Existing `ax_learned_memory` answers are additive; the `tools/list` ceiling is unchanged.
   - Orchestration's replica rule and P13's admin log are unchanged apart from `sweep`.
4. **Specification validator (L5 under OD-03).**
   - PASS, FAIL, BLOCKED or NOT_APPLICABLE per P14-AC01–AC07 and per step A–H, with the OD-26 deferrals marked DEFERRED.
   - Check the deletion contract step by step against `sweep`, the docs and the deferred model steps.
   - Check that no deferred feature is presented as enabled, and that nothing activates or synchronises a model.
5. **Static checks without a build.**
   - Signatures called against signatures defined, for every cross-crate call added in R02–R08.
   - cfg gates: the R06 code exists only with `replication`; R07's replica check compiles with and without `orchestration`.
   - Every new test file is registered (cargo discovers `tests/*.rs`; `crates/ax-cli/Cargo.toml` has no `[[test]]` entries, so `p14_replication.rs` gates its server cases with `#[cfg(feature = "replication")]`, as `tests/server_command.rs:48, 61` does).
   - `git diff --stat` of the phase shows nothing in `crates/ax-web`, `crates/ax-desktop-client` or `.github/workflows`.

**What the combined OD-33 build must add for P14** (owner question 15):
- Crates in fmt, clippy `-D warnings` (with and without intelligence) and tests: `ax-capability`, `ax-db`, `ax-global-db`, `ax-knowledge`, `ax-training`, `ax-mcp`, `ax-cli`, plus `ax-usage` if R08 runs. `ax-replication-setup` and `ax-memory` are not changed; their tests run as regression only.
- The replication feature set, as CI runs it: `cargo nextest run -p ax-mcp -p ax-cli --no-default-features --features "ax-cli/replication ax-cli/intelligence"` and clippy with the same features (`.github/workflows/ci.yml:101, 129`), so `server_*` code and `p14_replication.rs` are built and run.
- The slim check with `minimal-grammars mimalloc replication orchestration intelligence` (`ci.yml:178`) and the default check (compiles ax-web against the additive changes), with `AX_SKIP_WEB_BUILD=1`.
- `docs/PARITY.md` regenerated once (`AX_UPDATE_GOLDEN=1`) for the two new actions.
- The OD-34 disk rule, an isolated HOME, and the root-only tests skipped as before. The `p14_replication` scenario binds loopback ports only.

A FAIL opens a corrective phase P14-C01 with a budget recorded before delegation (§1.5). The phase status then becomes "implemented, audited, not built" (OD-33). VERIFIED waits for the combined P13–P15 boundary build and its evidence.
