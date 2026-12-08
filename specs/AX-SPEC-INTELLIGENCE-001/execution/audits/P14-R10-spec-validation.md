# P14-R10 independent specification validation

- **Validator:** an independent read-only spec-validator agent (L5 under OD-03).
- **Head:** `9489a0ff`, rounds P14-R01 to R09.
- **Build:** nothing was compiled or run (OD-33).
- **How it read the code:** read, grep and glob only, with no shell. It stopped at its turn limit and then reported from what it had read, at the orchestrator's request.

**Verdict: PASS, on reading only.**

| | P0 | P1 | P2 | P3 | P4 | P5 |
|---|---|---|---|---|---|---|
| VERIFIED | 0 | 0 | 0 (introduced by P14) | 2 | 4 | 1 |
| SUSPECTED | – | – | – | 1 | 2 | – |

- The pre-existing replication finding F01 (P2) stays open under OD-37 answer 1. It is listed as SV-F01 and does not fail the phase.
- Every learned-model item is DEFERRED under OD-26. No deferred capability is presented as available.

## Coverage limits

Items not read are **unverified**, not cleared.

**Read**, in full or in the relevant part:
- SPEC.md P14 (lines 429–444), the plan, OD-37, and round records R02, R04, R06, R07 and R09;
- `replication_binding.rs`, `server_binding.rs`, and parts of `server_exchange.rs` and `server_replica.rs`;
- `access.rs:1255-1305`;
- in ax-knowledge: `project.rs`, `sources/memory.rs`, `engine/extract.rs`, and the source check, `affected` and `sweep` in `service.rs`;
- in ax-training: `package.rs` and `service.rs`;
- the `ax_learned_memory` gates in ax-mcp;
- parts of `p14_replication.rs` and `p14_replication_sources.rs`;
- `docs/LEARNED_MEMORY.md`.

**Unverified:**
- **ax-knowledge internals:** `store.rs`, `reflection/store.rs`, `config.rs` and `model.rs`, beyond grep hits. This includes the rule that a project may only shorten `leaseDays`.
- **ax-usage cache clearing:** the bodies of `context_cache.rs` and `reuse_cache.rs`, so the project-only scope of the cache clear.
- **The rest of the surfaces:** `server_http.rs` beyond its call sites; `admin_tool.rs`, `event_source.rs`, `tool_schemas.rs` and `tools_rest.rs`; and in ax-cli, `learned_memory.rs` and `memory.rs`.
- **`docs/REST.md`.**
- **Test bodies:**
  - `p14_transfer` and `p14_isolation`: only the test names were read;
  - `p14_deletion`, `p14_artifacts`, `memory_parity` and the 0700/0600 mode-walk test: not read.
- **Spec background and other rounds:** `SPEC-AMENDMENTS.md`, the ADRs and the threat model, and round records R01, R03, R05 and R08.
- **"No statement" claims:** the claims for the call log, the verbose log and `ax_logs`.
- **The ax-admin proxy path.**
- **Discovery and generated instructions:** that they name no deferred operation.
- **Compilation, cfg gating, clippy, and every test result.**

## Steps

| Step | Verdict | Evidence |
|---|---|---|
| A permission boundaries | PARTIAL, as planned. Model and inference boundaries are DEFERRED (OD-26) | `affected` and `sweep` are admin-only remotely (`tools.rs:7108-7113`, `remote/server.rs:915-917`). The client scope follows the registry (`server.rs:2305-2306`). Replica memories are at most Unverified (`sources/memory.rs:162-168`, `281-289`). Peer graph edges are excluded in SQL (`sources/graph.rs:92`, `120-121`). Tests: `p14_isolation.rs:352`, `:545`, `p14_replication_sources.rs` |
| B eligibility, consent, transfer | MET for model-free paths. Closed with no consent switch (OD-37 q12) | `p14_transfer.rs:64-222`; `docs/LEARNED_MEMORY.md:208-226` |
| C storage, integrity, formats | MET for plumbing. Encryption is DEFERRED by OD-37 q10. Secure model loading and base-model hashes are DEFERRED (OD-26) | Adapter content check: `package.rs:592`, `641-775`. `secure_delete`: `store.rs:195-200`, `450`, `529`, the reflection store, and `jobs/store.rs:170-172`. Tests: `store_tests.rs:1080`, `jobs/store.rs:1189` |
| D replication | PARTIAL. Manifest and model-artifact sync are DEFERRED (OD-26) | The `learned_artifact_replication` section is at `deferred.rs:321`, with a test at `:393`. The binding contract is `replication_binding.rs:1-313`. Ordinary replication is unchanged |
| E replica policy | PARTIAL. Compatibility checks are DEFERRED (P09) | Revoked nodes leave the merge: `server_exchange.rs:373-377`, `427-431`, `450`, and `access.rs:1278-1290`. The lease is in `replication_binding.rs:162-172` and `project.rs:128-170`. `source_revoked` is set at `extract.rs:65-70`. Training is refused on a Replica and when the role cannot be read: `ax-training service.rs:1078-1089`, `tools.rs:7211-7239`, `7678`, `learned_memory.rs:596` |
| F offline | PARTIAL (SV-F03) | Replica copies of native events are deduplicated at `sources/memory.rs:140-147` |
| G deletion and revocation | PARTIAL. Model revocation and retraining are DEFERRED (OD-26) | The read-time check is `service.rs:2045-2209`. `affected` is at `:2313-2405` and `sweep` at `:2449-2660`, and `sweep` reports `model: deferred (OD-26)` (`:2218`). The adapter revocation marker is at `package.rs:777-928`. Cache clearing on purge is at `tools.rs:3258-3319` and `5413-5426` |
| H boundary tests | PARTIAL. Model cases are NOT_APPLICABLE (OD-26) | Six new `p14_*` test files exist |

## Acceptance criteria

| Criterion | Verdict | Evidence |
|---|---|---|
| AC01 isolation and revocation tests pass | MET by reading, not run | `p14_isolation.rs`, `p14_replication_sources.rs` |
| AC02 no unauthorised transmission | MET by reading | `p14_transfer.rs`; `docs/LEARNED_MEMORY.md:208-226` |
| AC03 invalidated models inaccessible | DEFERRED for models (OD-26). The model-free analogue is built | `service.rs:2204-2209`; `package.rs:607-612`; `p14_deletion.rs:323` |
| AC04 replica recovery policy enforced | MET by reading | `server_replica.rs:307-309`, `server_binding.rs`, `project.rs:128-170`; `p14_replication.rs:260-360` |
| AC05 offline duplicates prevented | PARTIAL (SV-F03) | `p14_replication_sources.rs:432` |
| AC06 ordinary replication preserved | MET by reading | Snapshot, Dataset and protocol 3 are unchanged; the publish path only gains a filter |
| AC07 deletion limitations documented honestly | MET | `docs/LEARNED_MEMORY.md` |

## Documented limitations (`docs/LEARNED_MEMORY.md`)

| Limitation | Where |
|---|---|
| Deletion does not cross nodes | `:406-423`, `:1001` |
| Open P2 F01 in ordinary replication | `:358-364`, `:1008-1010` |
| Applied copies stay after revocation | `:411-412` |
| Full-disk encryption advice | `:291-292`, `:1006-1007` |
| Logs follow their retention | `:303-312`, `:1003-1005` |
| No weights to erase | `:314-318` |
| Backups | `:319-321` |
| Disconnected replicas | `:413-414` |

## Deviations

None from OD-26, OD-33 or OD-37 within what was read. One refinement is noted as SV-F10.

## Findings

| id | sev | status | statement | fix |
|---|---|---|---|---|
| SV-F01 | P2 | VERIFIED, pre-existing, accepted (OD-37 q1) | Ordinary replication loses `status`, `trust_level`, `instruction_like` and `author`. P14 guards only the learned side (`sources/memory.rs:281-289`). This is documented | A wire change (protocol 4) under the replication spec |
| SV-F02 | P3 | VERIFIED | The lease and a refusal take effect only at the next consolidate or sweep. Records derived from a revoked replica stay readable through `show` and `list` until then (`service.rs:2204-2209` checks missing sources only). The docs say "the next run" but do not warn that reads stay open until then | Apply the lease at read time, or say so in the docs |
| SV-F03 | P3 | VERIFIED | The offline proof is synthetic: the F10 test inserts rows directly (`p14_replication_sources.rs:436-445`). No test drives a real offline import and checks session and turn identity, `memory:<event id>` lineage, or the permission re-check at import | Add a test that goes through the real import |
| SV-F04 | P3 | SUSPECTED | `p14_replication.rs:260-360` does not check that the revoked node's learned records are invalidated. The lease tests use a hand-written binding | Confirm in the OD-33 build |
| SV-F05 | P4 | VERIFIED | `Unbound` admits replica sources (`project.rs:157-159`). A refused Replica whose checkout is moved or copied therefore escapes the lease. The data stays at most Unverified | Treat a binding that is recorded but does not match as refused |
| SV-F06 | P4 | VERIFIED | The read-time check covers missing sources only. A source that is disabled, rejected or downgraded is not re-checked (`service.rs:2060-2200`). §5.3 asks for a check of "source validity" | Document it, or extend the check |
| SV-F07 | P4 | VERIFIED | `affected` and `sweep` do not use the caller (`service.rs:2355`, `2491`). The admin check exists only in the surfaces | Document it, or check in the service |
| SV-F08 | P4 | VERIFIED | R04's residual: `affected` misses a dataset whose cited record a plain consolidate already invalidated, until a build or sweep runs. Reads stay safe | None needed |
| SV-F09 | P4 | SUSPECTED | `primary_refused` matches on error text (`server_replica.rs:307-309`). Changing that wording would silently disable the refusal record | Use a typed error |
| SV-F10 | P5 | VERIFIED | The pickle check is narrower than the plan (`0x80` plus protocol 2–5). The structure check still decides | None |

## crates/ax-web and crates/ax-desktop-client (checked by the orchestrator with git)

- `git diff --stat origin/main HEAD -- crates/ax-web crates/ax-desktop-client` is empty, so the branch is identical to main.
- The only commits after `1e45c940` that touch either crate are main's own dependency bump (`f1f26f1d`, `@uiw/react-md-editor`), which arrived through the merge. No P14 round touched them.
