# P01.A / P01.B — Architecture inventory for an optional Learned Memory layer

| Field | Value |
|---|---|
| Spec | AX-SPEC-INTELLIGENCE-001 rev 1.0 |
| Phase / steps / round | P01 / P01.A + P01.B / P01-R01 |
| Role | Architecture auditor (read-only on code) |
| Base SHA | `a7a5a83ad1fc44992b040e45311fd3044090b6a3` (verified with `git rev-parse HEAD`) |
| Date | 2026-12-06 |
| Mode | ax MCP and `ax` CLI not available: Mode DEGRADED, AX OFFLINE. Evidence came from Grep/Glob/Read only. No build, no test, no cargo command was run. |

All `path:line` references are relative to the repository root at the base SHA.

## 1. Summary

- AX already has most of the subsystems the spec asks to reuse. Each lives in a different store and has its own ID scheme:
  - **Memory vault.** `ax-memory` stores records in project `.ax/ax.db`. Recall combines FTS5, a hash-v1 vector and RRF. It has tiers, cues/triggers and `Depth::{Hot,Archive,Backup}`.
  - **Neural layer.** `ax-neural` has a model registry with register/promote/rollback, a feedback dataset, evaluation, and a pure-Rust CPU `Backend` trait. ONNX is behind a non-default feature.
  - **Sessions and turns.** `ax-usage` stores them in `~/.ax/usage.db` (`ax_session`, `ax_session_turn`, `ax_durable_*`).
  - **Scheduler.** `ax-orchestrator` has a cron/interval/event scheduler, a run queue with leases and fencing, and a supervisor hosted by `ax mcp remote serve` and `ax server run`.
  - **Offline import.** `ax-offline` has an event spool and an idempotent `Importer` trait.
  - **Node replication.** `replication` feature; `server_snapshot`, `ax-db/replication.rs`, `ax-usage/replication.rs`.
- **No "memory provider" or "retrieval provider" trait exists.** Retrieval is a set of free functions, for example `ax_memory::brain::search` and `ax_memory::recall_for_prompt_near`. The trait-shaped extension points closest to the spec are:
  - `ax_neural::runtime::Backend` (embedding)
  - `ax_orchestrator::exec::Runtime` and `ContextProvider`
  - `ax_offline::engine::Importer`
  - `ax_orchestrator::settings::ModuleSource` (opt-in module setting)
- **Configuration is JSON, not TOML.** The sources are project `ax.json`, machine `~/.ax/config.json` and `.ax/ship.toml`. One established pattern fits an opt-in `learned_memory` module: the machine decides and the project may only restrict. The orchestration module uses it (`crates/ax-orchestrator/src/settings.rs:1-7`, `crates/ax-mcp/src/settings_tool.rs:1-9`).
- **Documented but absent.** `docs/specs/ax-intelligence/` (STATE.md, PROVIDERS.md, EVIDENCE.md) describes a crate `crates/ax-intelligence` that is not in the workspace at this SHA. It covers providers, router, jobs, learning, proposals and storage. The crate is absent from `crates/` and from the workspace `members` in `Cargo.toml`, and no Rust file references it. See P01-F101.
- **Old ax.** `crates/ax-web`, `crates/ax-desktop-client` and code gated on `web`/`desktop` are old ax and must not be written (`.agents/rules/slim-ax-only.mdc`). Every crate a learned-memory layer would need is linked by the slim build.

## 2. Component inventory

Slim column: "yes" means the crate is linked by `ax-cli --no-default-features --features "minimal-grammars mimalloc replication"` (`slim/build.sh:26-27`). The non-optional dependencies of `ax-cli` are listed in `crates/ax-cli/Cargo.toml` `[dependencies]`.

| Component | Crate / path | Responsibility | Key types / functions (file:line) | Slim? | Reuse potential for learned memory |
|---|---|---|---|---|---|
| Memory vault | `crates/ax-memory` | Persistent decisions, fixes and conventions in project `ax.db`. Recall uses FTS5, a vector and confidence decay. | `lib.rs:1-4` (purpose); `brain::Depth` `brain.rs:46-63` (hot/archive/backup); `brain::SearchRequest` `brain.rs:67-74` (query, cue, id, depth, files, limit); `brain::search` `brain.rs:529`; `brain::normalize_cue` `brain.rs:89`; `brain::confirm_memory` `brain.rs:1065`; `brain::consolidate` `brain.rs:1092-1096` (a no-op that returns `Ok(0)`); status constants `brain.rs:41-43` (`active`/`candidate`/`rejected`); `recall_for_prompt` `lib.rs:105-112` | yes | **High.** This is the authoritative-record source for consolidation (spec 5.1). `candidate` status plus `confirm_memory` is an existing human-confirmation gate. `consolidate` exists as an empty hook. |
| Memory schema | `crates/ax-db/src/migrations.rs` | `memories` + FTS5 + triggers (`:133-167`); `embedding` BLOB (v10, `:168-172`); `tier`, `embedding_model`, `status`, `memory_cues`, `memory_links` (v24, `:376-395`); `memory_tombstones` `:590`; `memory_anchors` `:618`; `memory_access` `:632`; `memory_episodes` `:645` | `CURRENT_SCHEMA_VERSION = 56` `:7` | yes | **High.** Tombstones and anchors support revocation and lineage. The table has **no** `project_id`, owner or ACL columns; isolation comes from one DB file per project. |
| Memory embedding | `crates/ax-memory/src/embed.rs` | Feature-hash 256-dim embedder `hash-v1`, used in every build | `EMBED_DIM` `:7`; `ACTIVE_MODEL="hash-v1"` `:10`; weights vector/FTS/graph 0.5/0.3/0.2 `:25-28`; `embed_labeled` `:52` | yes | Medium. The stored `embedding_model` column allows multiple models per row. |
| Memory turns / history | `crates/ax-memory/src/turns.rs`, `history.rs` | Turn records as memories (`kind=turn`, recall-only); 90-day retention | `TurnRecord` `turns.rs:21-26`; `TURN_RETENTION_DAYS=90` `turns.rs:17`; `redact_secrets` `turns.rs:984`; `HistoryQuery` `history.rs:16` | yes | High for episodic input to reflections. Retention bounds how far back data reaches. |
| Memory shared sync | `crates/ax-memory/src/sync.rs` | Export/import of `.ax/memory/shared.jsonl` | `default_shared_path` `:21-23`; `memory_sync_enabled` `:255` | yes | Low/medium (git-carried sharing). |
| Memory backups | `crates/ax-memory/src/backup.rs` | `.ax/backups/memory` | `:33` | yes | Pattern for atomic artifact backup. |
| Recall-only kinds | `crates/ax-memory/src/types.rs` | `RECALL_ONLY_KINDS` (`turn`, `doc`, `graph_diff`, `activity`, `file_change`) `:15`; `MEMORY_KINDS` `:26` | | yes | Training-eligibility filter input. |
| Neural Intelligence | `crates/ax-neural` | Required ranking layer; optional runtimes; feedback, model registry, evaluation, share packet | `lib.rs:1-4`; `NeuralConfig` `config.rs:4-26` (incl. `automatic_training`, `automatic_model_promotion`, `share_learning_data`); `load` from `ax.json` key `neural` `config.rs:75-99`; `lock_required` forces `automatic_training=false` and `automatic_model_promotion=false` `config.rs:101-114` | yes (`neural-runtime` is on in ax-cli: `crates/ax-cli/Cargo.toml:46`) | **High.** Closest existing analogue to a learned-memory lifecycle. |
| Neural model registry | `crates/ax-neural/schema.sql`, `store.rs` | `neural_model(model_id, version, model_type, dataset_version, checksum, platforms, metrics_json, promoted)` `schema.sql:26-37`; `register` `store.rs:475`; `promote` `store.rs:505`; `rollback` `store.rs:655`; `promoted_checksum` `store.rs:768`; `list_models` `store.rs:782`; `record_evaluation` `store.rs:932`; `training_export` `store.rs:995` | applied via ax-db migration `migrations.rs:692` and `:697` | yes | **High.** Reuse or extend it instead of creating a second registry. It lacks the spec 5.3 states (QUARANTINED, REVOKED and others), adapter/base-model revision, approval identity and project scope column. |
| Neural feedback / learning | `crates/ax-neural/src/learning.rs` | Validated feedback rows; secret-shaped filtering; promotion gating; dataset split; ranking-prior training | `FeedbackInput` `:4`; `validate_feedback` `:39`; `secret_shaped` `:133`; `promotable_model` `:188`; `promotion_allowed` `:202`; `split_dataset` `:368`; `train_ranking_prior` `:426`; CLI `ax neural learn` (never auto-promotes) `crates/ax-cli/src/main.rs:1815-1826` | yes | High. A dataset-versioned training precedent with secret filtering. |
| Neural runtime trait | `crates/ax-neural/src/runtime.rs` | `trait Backend { name, healthy, semantic, embed }` `:7-14`; `CpuBackend` (blake3, non-semantic) `:18-44` | | yes | Medium. Embedding-only; it has no generate/query method. |
| ONNX embedder | `crates/ax-neural/src/onnx_embed.rs` (feature `neural-ort`) | Loads `~/.ax/models/all-MiniLM-L6-v2.onnx`; no download at open `:2`, `:14-21` | feature `neural-ort = ["dep:ort","dep:tokenizers","neural-runtime"]` `crates/ax-neural/Cargo.toml:13`; `ort` with `download-binaries` `:16` | **no** (not enabled by ax-cli) | Precedent for an optional model runtime kept out of the default binary, with model files under `~/.ax/models`. |
| Neural share | `crates/ax-neural/src/share.rs` | Share packet; `trait Dialer` `:12`; only `NoopDialer` in production `:17-19` ("Never sent", `main.rs` Share help) | | yes | Shows "no silent transfer". |
| Code graph | `crates/ax-graph`, `ax-db`, `ax-extraction`, `ax-resolution`, `ax-context` | Traversal/search (`ax-graph/src/lib.rs:1`); SQLite storage (`ax-db/src/lib.rs:1`, `DB_FILENAME="ax.db"` `:25`); tree-sitter extraction with `trait LanguageExtractor` (`ax-extraction/src/lib.rs:31`); resolution `trait ResolutionContext` (`ax-resolution/src/types.rs:53`); `.ax` dir constant (`ax-context/src/directory.rs:7`) | versioned graph tables `graph_node_versions`/`graph_edge_versions` `migrations.rs:552-568` | yes | High as structural evidence and verification source. Unchanged by learned memory. |
| Sessions / turns registry | `crates/ax-usage` (`~/.ax/usage.db`) | `ax_session` `store.rs:206-222`; `ax_session_turn` `store.rs:226-241`; durable transcript `ax_durable_*` `store.rs:87-130`; `usage_db_path` (env `AX_USAGE_DB` or `~/.ax/usage.db`) `store.rs:340-349` | `turn_begin` `turn_lifecycle.rs:347`; `turn_finish` `:546`; `turn_fail` `:996`; CLI snapshots `<project>/.ax/cli-turns/<session>/<turn>.json` `turn_lifecycle.rs:3` | yes | **High.** Episodic source; carries `spec_id`, `plan_id`, `parent_session_id`. |
| Agent economics tables | `crates/ax-db/src/migrations.rs:307-372` | `agent_sessions`, `agent_turns`, `agent_tool_calls`, `agent_model_calls`, … in project `ax.db` | | yes | Low/medium (metrics, not authoritative content). |
| Scheduler / jobs | `crates/ax-orchestrator` | Agent registry, runs (state machine, queue, leases, kill switch, audit), schedules, events, supervisor | `lib.rs:1-6` ("Nothing runs by itself"); `schedule::Trigger::{Cron,Interval,Once,Startup,Manual,Event}` `schedule.rs:17-48`; `schedule::tick` `:445`; `service::acquire_lease`/`renew_lease`/`release_lease` `service.rs:184-240`; `Supervisor::start` `service.rs:360`; `replication_role` `service.rs:255`; tables `orch_runs`, `orch_schedules` `schema.rs:84`, `:141` | yes | **High.** Only an existing scheduler; jobs are agent runs. A training job needs a non-agent `Runtime` or a new job kind (see F104). |
| Orchestrator runtime trait | `crates/ax-orchestrator/src/exec.rs` | `trait Runtime { vendor, enforced, command, reported_cost_usd }` `:47-58` (builds a `CommandSpec` process `:40-44`); `ClaudeRuntime` `:62`; `trait ContextProvider` `:186-193` | `AxContext` implements it from graph, memory and policy `crates/ax-mcp/src/orchestration_host.rs:16-30` | yes | **High.** `Runtime` can wrap an external trainer process. `ContextProvider` is where learned-memory context could join graph and memory for agent runs. |
| Module settings | `crates/ax-orchestrator/src/settings.rs` | Machine (`~/.ax/config.json`) decides, project (`ax.json`) only restricts `:1-7`; `MachineSettings` `:28-48`; `trait ModuleSource` `:184` | MCP `ax_settings` keys `crates/ax-mcp/src/settings_tool.rs:38-59` | yes | **High.** Template for `learned_memory.*` opt-in settings. |
| Agent terminal | `crates/ax-agent` | Agent config, profiles, Cursor auth, built-in chat runner (`lib.rs:1`) | `run_agent_turn` (re-export, `lib.rs`) | yes | Low. Not an orchestration engine; orchestration lives in `ax-orchestrator`. |
| Offline import | `crates/ax-offline` | Transport-independent event spool `<project>/.ax/offline/pending/`, validation, recovery engine | `lib.rs:1-10`; `trait Importer { applied, apply }` `engine.rs:81-90` (idempotent, `event_id_reused` conflict); event types `model.rs:212-235` (memory.*, decision.recorded, lesson.learned, session.*, turn.*, spec.*, plan.*, context.*, test.result, error.recorded); `PROVISIONAL_PREFIX="offline:"` `ids.rs:10`; ID rules `ids.rs:16-30` | yes | High. Pending learned-memory operations could become new event types, but each needs validation and import rules. |
| Replication (graph/history) | `crates/ax-db/src/replication.rs`, `crates/ax-usage/src/replication.rs` | Content-addressed, project-scoped replication; fixed table whitelists | ax-db `TABLES` `:16-30` (graph + `agent_*`; **not** `memories`, **not** `neural_*`); usage `TABLES` `:20-34` (`ax_durable_*`, `ax_session`, `ax_session_turn`); `MAX_DATA_BYTES` 8 GiB `ax-db/src/replication.rs:15` | yes (`replication` feature) | High. Manifests could be added to a whitelist. Model artifacts are excluded by default under spec 6.2. |
| Replication (node snapshot) | `crates/ax-cli/src/server_snapshot.rs`, `server_exchange.rs` | Memories, rules and skills as `state/*.json`; independent of user memory export `:1-8`; `MAX_SNAPSHOT_BYTES` 8 MiB `:16`, `MAX_SNAPSHOT_FILES=4` `:17` | `ExchangeReply` `server_exchange.rs:14-18` | yes (`#[cfg(feature="replication")]` `main.rs:15-33`) | Medium. The snapshot file cap (4) and size cap limit adding new kinds. |
| Replication setup | `crates/ax-replication-setup` | Standalone node setup; credentials in memory/OS store only `setup.rs:1-6` | `server_config`, `server_discovery`, `credentials` modules | yes | Medium (role Primary/Replica gating). |
| AX Server | `ax server` (`crates/ax-cli/src/main.rs:830-834`, `ServerAction` `:943-990`) | Authenticated standalone node; `run --sync-interval-seconds`, `--auto-apply-memories` | starts orchestration `crates/ax-cli/src/server_http.rs:749` | yes (`replication`) | High. A host for scheduled workers. |
| Remote MCP server | `crates/ax-mcp/src/remote/server.rs` | `/projects/{project}/mcp` + health/host routes `:352-356`; scopes `ax:context`/`ax:write`/`ax:admin` `remote/auth.rs:25-27`; starts orchestration services `:3286` and memory seeding `:3291` | session TTL/limits `:23-30` | yes | High. The surface AX Admin uses. |
| AX Admin | `crates/ax-admin` + `web-ui` | Loopback UI that calls the remote MCP tools (`main.rs:10-11`; route `/remote/tools/{name}` `server.rs:307`); `trait SecretStore` `secrets.rs:4`, `TokenSource` `mcp.rs:124`, `LoginBackend` `login.rs:21` | runtime deps only `ax-remote-client`, `ax-utils` (`Cargo.toml:12-27`); ax-mcp/ax-core only dev-deps `:29-32` | yes (headless admin) | High. Learned-memory admin pages = new remote MCP tools + web-ui pages; no server-side code in ax-admin needed beyond the tool proxy. |
| BYO LLM offload | `crates/ax-reasoning/src/config.rs` | `OffloadConfig { url, model, key_env, effort, style }` `:33-39`; `ResolvedOffload` `:42` | | yes | Medium. Precedent for an external inference endpoint with the key taken from an environment variable. |
| Old ax | `crates/ax-web`, `crates/ax-desktop-client` | Command Center / desktop | `ax-cli` features `web`, `desktop` `Cargo.toml:15`, `:20` | **no** | **Forbidden to write** (`.agents/rules/slim-ax-only.mdc`). |

## 3. Feature and deployment matrix

`ax-cli` features (`crates/ax-cli/Cargo.toml:11-28`):

| Feature | Definition | Full (`default`) | Slim (`slim/build.sh:26-27`) |
|---|---|---|---|
| `default` | `["web","desktop","self-update"]` `:13` | on | off |
| `web` | `dep:ax-web` + `replication` `:15` | on | off |
| `replication` | `dep:ax-replication-setup`, `ax-mcp/replication` `:18` | on (via web) | **on** |
| `desktop` | `web` + `dep:ax-desktop-client` `:20` | on | off |
| `self-update` | `[]` `:22` (UNVERIFIED line, inferred from block) | on | off |
| `minimal-grammars` | `ax-extraction/minimal-grammars` `:24` | off | **on** |
| `mimalloc` | `dep:mimalloc` `:26` | off | **on** |
| `plugins-wasm` | `ax-extraction/plugins-wasm` `:28` | off | off |

Other crate features: `ax-neural` `neural-runtime` (on in ax-cli `:46` and ax-mcp `crates/ax-mcp/Cargo.toml:28`), `neural-ort` (off everywhere in shipped binaries; only scripts `scripts/neural-embed-bakeoff-ort.sh`, `scripts/neural-path-validate.sh`), `neural-lab` (tests only, `crates/ax-neural/src/lib.rs:8-31`). `ax-replication-setup` `test-fake-node` (tests only). `ax-memory` has `default = []` only.

| Deployment variant | What links | Learned-memory implication |
|---|---|---|
| AX Slim (headless) | ax-cli no-default + minimal-grammars, mimalloc, replication. All crates in §2 except ax-web and ax-desktop-client. Measured sizes are in `slim/README.md:122-125` (quoted, not re-run). | Any new provider must compile into slim without new heavy dependencies (spec 0.1). Use the `neural-ort` precedent: an optional feature or an external process. |
| AX Standard / full | Slim + `web`, `desktop`, `self-update` | Same core. The UI belongs only in ax-admin, not in ax-web. |
| AX Server | `ax server init/run` (replication feature) and `ax mcp remote serve`. Both host `orchestration_host::Services` (`crates/ax-mcp/src/orchestration_host.rs:1-6`). | The natural host for scheduler, registry and workers. A Replica does not run jobs (orchestrator `replication_role` `service.rs:255`; details UNVERIFIED). |
| AX Admin | Separate binary `ax-admin`. Talks only to the remote MCP endpoint. | Every learned-memory admin action must be a remote MCP tool with `ax:admin`/`ax:write` scope. |
| Optional workers | No dedicated worker binary exists. Orchestrator `Runtime` spawns a process from `CommandSpec`. | A trainer can be an external process launched through a `Runtime` impl, keeping Python/GPU out of the core. |

## 4. Existing abstractions and extension points

Traits found (workspace grep for `pub trait`, excluding old ax):

| Trait | Location | Fit for learned memory |
|---|---|---|
| `Backend` (embed) | `crates/ax-neural/src/runtime.rs:7` | Embedding only. A learned "query" provider needs a new trait or an extension. |
| `Runtime` | `crates/ax-orchestrator/src/exec.rs:47` | External training/inference process launch with enforcement flags and cost. |
| `ContextProvider` | `crates/ax-orchestrator/src/exec.rs:186` | Injects context into agent runs. A router could add learned hints here, labelled advisory. |
| `ModuleSource` | `crates/ax-orchestrator/src/settings.rs:184` | Opt-in module state with machine and project layers. |
| `VendorAdapter` | `crates/ax-orchestrator/src/vendor.rs:66` | Vendor file generation (relevant to seeding, P01.D). |
| `Importer` | `crates/ax-offline/src/engine.rs:81` | Idempotent import of offline learned-memory operations. |
| `Dialer` | `crates/ax-neural/src/share.rs:12` | Outbound transfer behind an explicit dialer; only Noop in production. |
| `SecretStore`, `TokenSource`, `LoginBackend` | `crates/ax-admin/src/secrets.rs:4`, `mcp.rs:124`, `login.rs:21` | Admin credentials. |
| `PrProvider` | `crates/ax-remote/src/provider.rs:31` | Not relevant. |
| `LanguageExtractor`, `ResolutionContext` | `crates/ax-extraction/src/lib.rs:31`, `crates/ax-resolution/src/types.rs:53` | Graph only. |

No `MemoryProvider`, `RetrievalProvider` or router trait exists. Memory retrieval is concrete: `ax_memory::brain::search` `brain.rs:529` and `recall_for_prompt_near` (`lib.rs`).

`docs/EXTENSION_POINTS.md` lists these for memory:
- Memory "Embed" (`embed_text`) and "Hybrid recall" (`store::recall`, weighted RRF with graph reserved).
- Offload (`ax-reasoning` `OffloadConfig`).
- Enrich, described as "planned: isolated graph layer + confidence `synthesized`".

It also documents Command Center hooks in `ax-web`. Those are old ax and must not be extended.

## 5. Storage locations and formats

| Store | Location | Format | Evidence |
|---|---|---|---|
| Project DB | `<project>/.ax/ax.db` | SQLite (sqlx), WAL; numbered migrations, current v56 | `crates/ax-db/src/lib.rs:25`, `:55`; `migrations.rs:7` |
| Usage/session DB | `~/.ax/usage.db` (override `AX_USAGE_DB`) | SQLite; schema fingerprint in `user_version` | `crates/ax-usage/src/store.rs:12`, `:340-360` |
| Global DB | `~/.ax/global.db` | SQLite, multi-tenant | `crates/ax-global-db/src/lib.rs:1` |
| Project config | `<project>/ax.json` (alias `.ax.json`) | JSON | `crates/ax-core/src/project_config.rs:1-8`; `crates/ax-neural/src/config.rs:75-99` |
| Machine config | `~/.ax/config.json` | JSON | `crates/ax-core/src/project_config.rs:4`; `crates/ax-mcp/src/settings_tool.rs:81` |
| Ship settings | `<project>/.ax/ship.toml` | TOML | `crates/ax-mcp/src/settings_tool.rs:4-5` |
| Local models | `~/.ax/models/` | ONNX + tokenizer.json | `crates/ax-neural/src/onnx_embed.rs:2`, `:14-21` |
| Shared memory export | `<project>/.ax/memory/shared.jsonl` | JSONL | `crates/ax-memory/src/sync.rs:21-23` |
| Memory backups | `<project>/.ax/backups/memory` | (format UNVERIFIED) | `crates/ax-memory/src/backup.rs:33` |
| CLI turn snapshots | `<project>/.ax/cli-turns/<session>/<turn>.json` | JSON | `crates/ax-usage/src/turn_lifecycle.rs:3` |
| Offline spool | `<project>/.ax/offline/pending/` (+ processing claims) | JSON events + `.ready.json` | `crates/ax-offline/src/lib.rs:4-6`; `engine.rs:94` |
| Replication data | `state/datasets.json`, prefix `ax-replica/`, 512 KiB chunks | content-addressed | `crates/ax-db/src/replication.rs:12-15` |
| Node snapshot | `state/memories.json`, `state/rules.json`, `state/skills.json` | JSON | `crates/ax-cli/src/server_snapshot.rs:20-22` |

Spec 6.3 calls for `<existing protected AX storage>/learned-memory/<project-id>/`. The existing convention for large machine-level artifacts is `~/.ax/models/`. The existing convention for project data is `<project>/.ax/`. No quota or retention framework covers both. Turn retention is 90 days (`turns.rs:17`), and `ax-usage` has a `retention` module (`crates/ax-usage/src/lib.rs`).

## 6. Scheduler and job findings

- **Only general scheduler:** `ax-orchestrator`.
  - Triggers are Cron (5-field, timezone), Interval, Once, Startup, Manual and Event, with debounce and cooldown (`schedule.rs:17-48`).
  - Overlap and missed-run policies exist (`schedule.rs:54`, `:65`).
  - The run state machine, queue, leases with fencing and audit live in `runs.rs` and `service.rs:184-240`.
  - Event sources cover specs, plans, memory and Git (`lib.rs` `sources` module doc).
- **Off by default.** `orchestration.enabled` defaults off (`settings.rs:26-27` comment: "Defaults: off, nothing automatic"). Nothing runs unless the module is enabled (`lib.rs:1-6`, `exec.rs` `ExecOptions.enabled`).
- **Hosted by long-running processes:** `ax mcp remote serve` (`crates/ax-mcp/src/remote/server.rs:3286`), `ax server run` (`crates/ax-cli/src/server_http.rs:749`) and `ax orch` (`crates/ax-cli/src/commands/orch.rs:1304`).
- **Run model.** A run is an *agent run*. `Runtime` produces a process `CommandSpec`, and `RUNTIMES = ["claude"]` (`settings.rs:26`). A "consolidate/build dataset/train/evaluate" job is not a vendor agent. It needs either a new non-agent runtime/job kind or a separate job type that reuses the leases and the cron code. This is a design decision for P02 or P11, not a defect.
- **Other background loops** are process-maintenance only:
  - daemon idle backstop and exe watch: `crates/ax-mcp/src/daemon.rs:309-345`
  - remote heartbeat: `remote/server.rs:3261`
  - replica pull: `--sync-interval-seconds`, `main.rs` ServerAction
- **No synchronous training in preflight.** `ax neural learn` is a CLI command (`main.rs:1815`). `lock_required` forces `automatic_training=false` (`crates/ax-neural/src/config.rs:110-113`).

## 7. Session / turn ID lifecycle

| ID | Format | Minted at | Stored |
|---|---|---|---|
| MCP chat session | `axs_` + 16 hex of UUIDv4 | `crates/ax-mcp/src/chat_session.rs:14-17`; resolution order arg → hook → connection → mint `:19-35` | `ax_session` in usage.db `crates/ax-usage/src/store.rs:206-222` |
| CLI session | `axs_` + 16 hex of SHA-256(nanos, pid, seq) | `crates/ax-usage/src/cli_session.rs:105-117` ("same shape the MCP server mints") | same |
| CLI turn | `trn_` + 16 hex SHA-256(session, nanos, pid, seq) | `crates/ax-usage/src/turn_lifecycle.rs:69-78`, used in `turn_begin` `:347-365` | `ax_session_turn` `store.rs:226-241`; snapshot JSON in `.ax/cli-turns/` |
| Turn memory | `memories` row, `kind=turn`, `source=turn-hook` / `cli-turn` | `turns.rs:15`; `turn_lifecycle.rs:20` | project ax.db |
| Offline provisional ID | `offline:` prefix, mapped to canonical on import | `crates/ax-offline/src/ids.rs:10` | `offline_id_map`, `offline_applied` (`crates/ax-db/src/offline_id_map.sql:4`, `offline_applied.sql:5`) |
| Project id (usage.db) | canonicalised absolute path string | `crates/ax-usage/src/context_cache.rs:453-458` | `project_id` columns |

Replication keeps session IDs and excludes replica-origin sessions with `session_id NOT GLOB 'replica_*'` (`crates/ax-usage/src/replication.rs:132`). `ax_session` and `ax_session_turn` are optional tables for older peers (`:35-38`).

## 8. Gaps against the spec §2 target architecture

| Spec §2 element | Existing | Gap |
|---|---|---|
| Shared capability and authorisation layer | MCP tool registry (`crates/ax-mcp/src/tools.rs`); remote scopes `ax:context/write/admin`; CLI uses `invoke_shared_tool` (e.g. `crates/ax-cli/src/commands/session_cmd.rs:92`) | No per-record ACL. Covered by P01.C. |
| Context orchestrator / memory router | Preflight assembly in ax-mcp; `ax_neural::rank::plan`; `fuse_scores`/`should_abstain` (`ax-memory` `lib.rs` re-exports) | No router abstraction and no provider trait for "lexical + semantic + graph + learned". |
| Evidence verification against current sources | Anchors (`memory_anchors`), tombstones, graph versions, staleness (`crates/ax-mcp/src/staleness.rs`) | No generic verify-claim-against-source API. UNVERIFIED whether staleness covers memory. |
| Incremental consolidation | `brain::consolidate` exists but returns 0 by design (`brain.rs:1092-1096`) | The decision was made on purpose ("Decisions are stored only when a person confirms one"). Learned-memory consolidation must respect it and use `candidate` → `confirm_memory`. |
| Verified reflections / versioned dataset | `neural_feedback`, `split_dataset`, `training_export`, `dataset_version` field | No reflection store. No dataset manifest with record hashes, lineage or permission scope. |
| Optional isolated training | `train_ranking_prior` (in-process, ranking prior only) | No external trainer, LoRA or adapter handling. |
| Evaluation | `record_evaluation`/`last_evaluation`, bake-off modules, benchmark fixtures `benchmarks/memory/*.json` (`lib.rs` includes) | No learned-memory eval set; evidence-coverage metric absent. |
| Project-scoped model registry | `neural_model` | Missing: project_id, lifecycle states beyond `promoted`, base-model revision, adapter checksum, approval identity, revocation. |
| Learned memory provider | `Backend` (embedding) | None. |
| Configuration `[learned_memory]` TOML | JSON `ax.json` + `~/.ax/config.json` | Format mismatch with spec 6.2 (spec marks it as proposed). |
| Replication of manifests | Whitelists in ax-db/ax-usage replication; node snapshot | New tables need whitelist entries. The snapshot is capped at 4 files and 8 MiB. |

## 9. Findings

Severity is proposed on the P0 (highest) to P5 scale and is not approved.

| ID | Path | Description | Severity | Confidence | Blocking? |
|---|---|---|---|---|---|
| P01-F101 | `docs/specs/ax-intelligence/STATE.md`, `PROVIDERS.md`, `EVIDENCE.md`; absent `crates/ax-intelligence` | The docs describe a built and tested crate `ax-intelligence` that is absent at this SHA. Its contents are listed: provider dialects, router, jobs (cron, lease and fencing), learning (versioned strategies, holdout activation, rollback), proposals, storage with down scripts, and config key `"intelligence"`. Only `main` and the session branch are present locally, and the crate is not in workspace `members`. A learned-memory design must not cite it as existing. It must also decide whether to recover it from `feat/ax-intelligence` (not present in this clone) or treat it as reference only. Otherwise the spec 0.1 duplicate-subsystem risk applies. | P1 | High (absence verified by `ls`, workspace list, grep) | Yes, for ADRs on provider, router, jobs and registry, until the owner states the branch status |
| P01-F102 | `crates/ax-neural/schema.sql:26-37`; `crates/ax-neural/src/store.rs:475-782` | An existing model registry has register/promote/rollback/checksum. It lacks a project scope column, the lifecycle states of spec 5.3, adapter/base-model revisions, approval identity and revocation. A second registry would duplicate it. | P2 | High | No (ADR input) |
| P01-F103 | `crates/ax-memory/src/brain.rs:1092-1096` | `consolidate()` is a deliberate no-op: decisions come only from human confirmation. Any automatic consolidation for learned memory conflicts with this behaviour unless it goes through `candidate` status and `confirm_memory`. | P2 | High | No; needs an explicit ADR |
| P01-F104 | `crates/ax-orchestrator/src/exec.rs:47-58`; `settings.rs:26` | The only scheduler runs vendor *agent* processes (`RUNTIMES=["claude"]`). No non-agent job kind exists for consolidation, dataset or training jobs. Leases, cron and the supervisor are reusable. | P2 | High | No |
| P01-F105 | `crates/ax-db/src/migrations.rs:133-145` | The `memories` table has no project, user, owner or ACL columns. Isolation is per project DB file. Spec 5.1 requires access scope and source permissions on derived records, which have no existing column to inherit from. | P1 | High | Yes, for the security ADR (P01.G / P14) |
| P01-F106 | `crates/ax-usage/src/context_cache.rs:453-458` | In usage.db `project_id` is the canonicalised local path. It is not stable across machines or replicas. A learned-memory artifact keyed by project id needs a portable identifier. A replication-level project id exists (`ServerAction --project`, `main.rs:953`), but how it maps to `project_scope` is UNVERIFIED. | P2 | Medium | No |
| P01-F107 | `crates/ax-neural/src/config.rs:101-114` | Neural config forces `automatic_training=false` and `automatic_model_promotion=false` in all cases. Spec 6.2 `learned_memory.training.enabled` / `auto_activate` must not silently reuse the `neural` keys, or must define precedence. | P3 | High | No |
| P01-F108 | `crates/ax-core/src/project_config.rs:1-8`; `crates/ax-mcp/src/settings_tool.rs:1-9` | Config is JSON (`ax.json`, `~/.ax/config.json`) plus `.ax/ship.toml`. Spec 6.2 shows TOML. Reuse the orchestration rule (machine decides, project restricts) and the `ax_settings` key mechanism. | P3 | High | No |
| P01-F109 | `crates/ax-db/src/replication.rs:16-30`; `crates/ax-usage/src/replication.rs:20-34`; `crates/ax-cli/src/server_snapshot.rs:16-22` | Replication uses fixed whitelists. `memories` and `neural_*` are not in the ax-db table list; memories travel through the node snapshot, which is capped at 4 files and 8 MiB. Manifest sync (spec 6.2 `sync_manifests=true`) needs explicit whitelist or snapshot changes and a size budget. | P2 | High | No |
| P01-F110 | `crates/ax-neural/src/lib.rs:1-4`; `docs/specs/ax-neural/adr-003-runtime.md`; `crates/ax-cli/Cargo.toml:46` | ADR 003 says the default binary has `runtime_built()==false`. The ax-cli and ax-mcp manifests enable `neural-runtime` unconditionally, so every shipped binary has the CPU backend. This is a documentation inconsistency (pure Rust, no ML dependencies). | P4 | Medium (no build run) | No |
| P01-F111 | `crates/ax-neural/Cargo.toml:33` | `ort` uses `download-binaries`, which fetches ONNX Runtime at build time when `neural-ort` is enabled. This is acceptable only because the feature is off in shipped builds. A learned-memory inference feature must not inherit this into slim. | P3 | High | No |
| P01-F112 | `crates/ax-admin/Cargo.toml:12-32`; `crates/ax-admin/src/server.rs:307` | AX Admin has no runtime dependency on ax-mcp or ax-core. All actions go through remote MCP tools. Learned-memory admin therefore needs remote MCP tools with scope checks first. UI work goes only in `crates/ax-admin/web-ui`. | P4 (informational) | High | No |
| P01-F113 | `docs/EXTENSION_POINTS.md` (Memory, Command Center sections) | The extension-point doc names no memory provider or router hook. It lists Command Center (ax-web) hooks, which are old ax and must not be extended. It needs updating once P02 defines the provider trait. | P4 | High | No |
| P01-F114 | `crates/ax-memory/src/turns.rs:17` | Turn memories are pruned after 90 days. Datasets built from turns lose lineage after pruning unless the dataset manifest snapshots hashes, as spec 5.2 requires. | P3 | High | No |

## 10. Unverified items

- `self-update` line number in `crates/ax-cli/Cargo.toml`. It was inferred from the features block; only `:13-28` for the other features was grepped.
- How replica nodes refuse to run jobs. `service::replication_role` exists (`service.rs:255`), but its use was not read.
- The format of memory backups (`backup.rs`) and the retention policy in `crates/ax-usage/src/retention.rs`. Neither was read.
- Whether `crates/ax-mcp/src/staleness.rs` covers memory records or only the graph index.
- The status of branch `feat/ax-intelligence` and whether the `ax-intelligence` crate was merged elsewhere or abandoned. It is not present in this clone.
- The mapping between the replication `--project` id and the usage.db `project_scope` path.
- `ax-mcp` tool names for neural, memory and session tools, and their remote scope requirements. These are left to P01.C.
- Binary sizes and baseline latencies. They are quoted from `slim/README.md` and `docs/specs/ax-intelligence/BASELINE.md` and were not re-measured.
- The MeMo references in spec §2. They are not examined here; that is P01.E.


## Corrections after audit P01-R04 (orchestrator, P01-C01-R01)

- Line references updated: `RUNTIMES` is at `ax-orchestrator/src/settings.rs:26`; `ort download-binaries` is at `ax-neural/Cargo.toml:33` (P01-F705).
- `feat/ax-intelligence` **is** on origin (tip `891c8200`); the note in section 10 that it is not present in this clone is superseded by ADR-000.
- Missing from the inventory (P01-F702): `ax-global-db` access roles, including **Approver** (`crates/ax-global-db/src/access.rs:8-14`), and `security_audit_log` (`ax-global-db/src/lib.rs:178`), both linked by slim `ax-cli` and `ax-mcp`. Reuse them for approval identity (ADR-006), confirmation (ADR-005) and audit (T1). `ax-telemetry` and `ax-tia` are linked but not yet assessed: open item for P02.A.
