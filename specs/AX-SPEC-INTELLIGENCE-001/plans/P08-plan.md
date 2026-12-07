# P08 plan: optional training runtime (plumbing), feasibility gate deferred

Spec: rev 1.1, P08.A–H, §6.1 (runtime and hardware), §6.2 (`[learned_memory.training]`), §5.3 (model lifecycle and storage). Owner decision OD-26: build the model-free parts, record the feasibility gate as **not measured (no capable hardware)**, and defer P09–P11.

ADRs:
- 004: learned memory is advisory
- 005: separate store with lineage
- 007: the machine decides, the project restricts

Threats:
- T1: a derived artifact leaks a source the requester cannot read
- T2: silent transfer of training data
- T3: source text that injects instructions

Auditors: performance, architecture, security, and an independent specification validator. Input: P07 as verified at `e00a137f`. Date 2026-12-07.

## Scope under OD-26

| Step | In this phase | Deferred |
|---|---|---|
| P08.A runtime contracts | Versioned trainer protocol outside the Rust core; licence and format fields in the contract | Choosing a concrete runtime (MLX, PEFT, llama.cpp) |
| P08.B hardware discovery | CPU, RAM, Apple Silicon, NVIDIA (presence only), explicit `unsupported` states | — |
| P08.C model evaluation | Allowed-model descriptor (id, exact revision, licence, size); no download | Evaluating 1.5B–7B models |
| P08.D LoRA workflow | Job request built from a P07 dataset; a stub trainer for tests | A real LoRA trainer |
| P08.E job lifecycle | Full lifecycle, progress, cancellation, checkpoints, recovery | — |
| P08.F limits | Memory, wall time, disk, parallel jobs, cost; external training denied | — |
| P08.G packaging | Adapter manifest: base revision, dataset manifest hash, checksum, compatibility, `draft`; never activated | Registry and activation (P09) |
| P08.H comparative evaluation | Evaluation contract; a retrieval baseline over the P07 held-out set; the feasibility record | Learned-side measurement |

## Decisions (within the spec and OD-26; recorded for the audit)

1. **A new slim crate, `ax-training`.**
   - Depends on `ax-knowledge` (datasets, project key, gate), `ax-utils`, `serde`, `sqlx`, `tokio` and `blake3`. No ML dependency: no mandatory runtime dependency (acceptance criterion).
   - In every build, and off unless all of these hold: learned memory is enabled (P06 gate), `learnedMemory.training.enabled` is true in the **machine** config (a project may only restrict), and a trainer command is configured in the machine config.
2. **Runtime contract (P08.A).**
   - The trainer is an external program. ax runs it with an argv list (never a shell) and a JSON request on stdin, and reads newline-delimited JSON events on stdout: `hello` (protocol version, runtime name and version, supported methods, licence note), `progress`, `checkpoint`, `metric`, `artifact`, `error` and `done`.
   - `protocol_version = 1`. An unknown major version or a malformed event fails the job closed.
   - The request carries:
     - absolute paths of the train and validation item files of one P07 dataset (held-out and test are never passed);
     - the base model descriptor (id, exact revision, licence, local path);
     - the method (`lora`), hyperparameters, seed, the output directory and the limits.
   - It contains no network endpoint. External training is denied (`allowExternalTraining` is false, machine-only), and the job environment drops proxy and credential variables.
3. **Hardware discovery (P08.B).**
   - Reports CPU cores, total RAM, OS and architecture, Apple Silicon (unified memory), and the NVIDIA GPU count and memory where `nvidia-smi` is on PATH (one short call with a timeout).
   - Each training method gets an explicit `supported | unsupported(reason)` state against `maxMemoryMb` (default 24,000). This container reports `unsupported`.
4. **Base model descriptors (P08.C).**
   - A machine-config list of allowed base models: id, exact revision hash, licence id, local path, parameter count and format.
   - A job may only use a listed model whose local path exists. Nothing is downloaded.
   - A model with an unknown licence is refused.
5. **Jobs (P08.D/E).**
   - Store: `<learned-memory>/<project-key>/jobs/jobs.db`, with a versioned schema and its own version table.
   - The job id is `job_` + blake3(project, dataset version, base model revision, method, canonical hyperparameters, seed). It is stable, so an identical job is refused as a duplicate (spec P11.E, prepared here).
   - States: `queued → running → (cancelling →) cancelled | failed | succeeded`. Every transition is appended to an event table.
   - One running job per machine and project: a lock file plus a store check.
   - Cancellation sends a `cancel` line on stdin, waits for a grace period, then kills the process group.
   - Checkpoints live under `jobs/<id>/checkpoints/`. After a crash, a `running` job with no live process becomes `failed (interrupted)`, and a resume starts a new attempt from the last checkpoint the trainer reported.
   - The dataset is revalidated (P07 `dataset_validate`) before start and again before packaging. A revoked dataset fails the job, and partial artifacts are deleted.
6. **Limits (P08.F).**
   - Enforced from outside the trainer:
     - wall time, with a kill;
     - output directory size, polled, with a kill when over the quota;
     - resident memory of the process tree, polled where the OS exposes it, else documented as advisory;
     - parallel jobs set to 1;
     - nice/low priority, so normal ax operations stay responsive.
   - A cost field (local only) records CPU and wall seconds.
   - External training is always denied in P08.
7. **Packaging (P08.G).**
   - On `done`, the artifact is checksummed (blake3) and an `adapter.json` manifest is written atomically. It holds:
     - the adapter id, project, base model id and exact revision, method, runtime name and version, protocol version;
     - the dataset version and manifest hash, the hyperparameters, the seed, the metrics;
     - the checksum and size, `created_at`, `state = "draft"` and `nondeterminism` notes.
   - Nothing reads it for inference. There is no activation path; P09 owns the registry.
8. **Evaluation and feasibility (P08.H).**
   - An evaluation contract: held-out items from a P07 dataset, metrics per spec §7 (Recall@k, MRR, evidence coverage, abstention precision and recall, latency), and per-system results.
   - The one system measurable here is a **retrieval baseline**. For each held-out answer item, run the existing memory recall on the question and check whether a source memory of its evidence is in the top k. The baseline uses only data already on the machine.
   - The feasibility record (`evaluations/feasibility.json`): `state = not_measured`, reason `no capable hardware (OD-26)`, the hardware report, and the baseline result when one was computed. It is never `positive` without a learned-side measurement.
9. **Surfaces.**
   - CLI: `ax learned-memory hardware`, `train [--dataset V] [--dry-run]`, `train status [job]`, `train cancel <job>`, `feasibility`, each with `--json`.
   - MCP `ax_learned_memory` actions: `hardware`, `train_status` and `feasibility` read with any grant; `train` and `train_cancel` are Admin and mutating.
   - The tool stays unlisted. Remote callers never receive local paths.
   - Docs: a Training section in `docs/LEARNED_MEMORY.md`.

## Rounds

| Round | Steps | Owner files | Content |
|---|---|---|---|
| P08-R01 | A, B, C, G types | new `crates/ax-training/**` (lib, `config.rs`, `protocol.rs`, `hardware.rs`, `models.rs`, `package.rs`, `jobs/{model,schema,store}.rs`), root `Cargo.toml` member, `Cargo.lock` path entry | Decisions 1–5 (types and store) and 7 |
| P08-R02 | D, E, F | `crates/ax-training/src/runner/**` | Decisions 5 and 6: spawn, protocol handling, limits, cancellation, checkpoints, recovery, packaging call |
| P08-R03 | H | `crates/ax-training/src/evaluation/**` | Decision 8: the evaluation contract, the retrieval baseline and the feasibility record. Runs in parallel with R02 |
| P08-R04 | surfaces | ax-knowledge `service.rs` is not touched; new service in `crates/ax-training/src/service.rs`; ax-cli `learned_memory.rs` and clap; ax-mcp `ax_learned_memory` actions, schema and remote gating; `crates/ax-mcp/src/event_source.rs`; seeded sections only if training is enabled; `docs/LEARNED_MEMORY.md` | Decision 9 |
| P08-R05 | tests | `crates/ax-training/tests/**`, CLI and MCP tests | A stub trainer: the test binary re-executes itself in stub mode. Scenarios: a full job to a draft adapter; cancellation; wall-time, disk and memory kills; a crash, then recovery and resume; duplicate refusal; a revoked dataset fails the job; held-out never passed; malformed protocol fails closed; no network or proxy environment variables; off by default; unsupported hardware reported; the feasibility record stays `not_measured` |
| P08-R06 | audit | — | Performance, architecture, security and an independent specification validator (L5 under OD-03) |
| boundary | — | — | fmt; clippy with and without intelligence; tests of ax-training, ax-knowledge, ax-mcp and ax-cli; slim and default checks. Needs the owner's yes |

## Acceptance mapping (P08 criteria under OD-26)

| Criterion | Plan |
|---|---|
| One optional local end-to-end pipeline demonstrated | With the stub trainer only: dataset → job → checkpoints → draft adapter package. A real model is deferred (OD-26) and recorded as a deviation |
| Safe cancellation and resource enforcement | Decisions 5 and 6; R05 scenarios |
| No mandatory core runtime dependency | Decision 1: no ML crates; the trainer is external and optional |
| Reproducible comparative evaluation | Decision 8: a reproducible retrieval baseline over a fixed P07 held-out set; the learned side is not measured |
| Feasibility decision recorded independently | Decision 8: `not_measured` under OD-26 |
| No production model activation | Decision 7: `draft` only; no activation path |
