# P14-R01 public API (for R02–R09)

Names fixed by this round. Everything in `ax_capability` is reachable from the crate root or its `actions` / `deferred` modules (and so through `ax_remote_client::capability`). The binding contract is `ax_db::replication_binding`.

## ax-capability: `ax_learned_memory` actions `affected` and `sweep`

`LEARNED_MEMORY_ACTIONS` now has 18 actions. The two new ones are appended after `list`, so the older order is kept:

| Action | Writes | Remote grant | Idempotent | CLI words | MCP schema | Exception |
|---|---|---|---|---|---|---|
| `affected` | `Never` (read) | `Admin` | yes | `learned-memory affected` | yes | none |
| `sweep` | `Always` | `Admin` | no (as `consolidate`) | `learned-memory sweep` | yes | none |

- OD-37 answer 13: both are admin-only on all three transports (MCP, REST by the generic route `/v1/projects/{project}/tools/ax_learned_memory`, CLI). There is no transport exception.
- `affected` is the only learned-memory read that needs the admin grant. Code that equates "read" with "any project grant" must now check the grant instead. The registry derives its client scope as `memory:read` (`client_scope_for(false)`) and `sweep`'s as `memory:write`.
- Neither is a deferred or unsupported operation, and neither is in a deferred section (tested).

## ax-capability: deferred section `learned_artifact_replication`

- New const `deferred::NEEDS_REGISTERED_MODEL` = `"needs a registered model (P09) and measured feasibility (OD-26)"`.
- `DEFERRED_SECTIONS` gains a sixth entry, last, so the P13 admin order is kept:
  - `id: "learned_artifact_replication"`
  - `title: "Replication of learned manifests and model artifacts"`
  - `step: "P14.D"`
  - `reason: NEEDS_REGISTERED_MODEL`
  - `operations: &[]`
- It covers spec §6.2 `[learned_memory.replication]` `sync_manifests` and `sync_model_artifacts`. Neither word is a capability, an action or a CLI word (tested). `Dataset.neural` is not reused (decision 7).
- The P13 section test now expects the reason per section: `FEASIBILITY_NOT_MEASURED` for the five P13 sections and `NEEDS_REGISTERED_MODEL` for this one.

## ax-db: `replication_binding` (decision 6, OD-37 answer 6)

New module `crates/ax-db/src/replication_binding.rs`. The change is additive: one `pub mod` line in `ax-db/src/lib.rs`, and nothing existing is changed.

```rust
pub const TABLE: &str = "ax_replica_binding";
pub const MAX_VALUE_BYTES: usize = 4096;
pub const DAY_MS: i64 = 86_400_000;

pub enum BindingRole { Primary, Replica }          // as_str(), parse() ("primary" | "replica")
pub struct BindingTarget {                         // what the node process binds
    pub cluster_id: String, pub project_id: String, pub node_id: String,
    pub role: BindingRole, pub offline_identity: String, pub canonical_root: String,
}
pub struct Binding {
    pub cluster_id: String, pub project_id: String, pub node_id: String,
    pub role: BindingRole, pub offline_identity: String, pub canonical_root: String,
    pub bound_at_ms: i64, pub last_success_ms: Option<i64>, pub refused_at_ms: Option<i64>,
}
impl Binding {
    pub fn matches(&self, offline_identity: &str, canonical_root: &str) -> bool;
    pub fn lease(&self, now_ms: i64, lease_ms: i64) -> LeaseState;
}
pub enum LeaseState { Live, Expired, Refused }     // as_str(): "live" | "expired" | "refused"

pub async fn ensure(pool: &SqlitePool) -> anyhow::Result<()>;
pub async fn write_success(pool: &SqlitePool, target: &BindingTarget, now_ms: i64) -> anyhow::Result<()>;
pub async fn write_refused(pool: &SqlitePool, target: &BindingTarget, now_ms: i64) -> anyhow::Result<()>;
pub async fn read(pool: &SqlitePool, offline_identity: &str, canonical_root: &str) -> anyhow::Result<Option<Binding>>;
pub async fn read_recorded(pool: &SqlitePool) -> anyhow::Result<Option<Binding>>;
```

Table: `ax_replica_binding(offline_identity TEXT PRIMARY KEY, cluster_id, project_id, node_id, role CHECK IN ('primary','replica'), canonical_root, bound_at_ms INTEGER NOT NULL, last_success_ms INTEGER NULL, refused_at_ms INTEGER NULL)`. It is in the project `ax.db` and has no migration (as `ax_replica_datasets`). It is in neither replicated `TABLES` list (tested), and `replication::export` copies `TABLES` only.

Semantics:
- **Key.** The primary key is the offline identity, so an `ax.db` holds one binding. The knowledge key stays the offline identity. The replication id (`project_id`) is its alias. No store is re-keyed.
- **`write_success`.** It validates the target:
  - cluster, project and node ids pass `replication::valid_id`;
  - the identity and the root are non-empty and unpadded, have no control characters and are at most 4096 bytes.
  Then it creates the table and upserts the row: `last_success_ms = now`, and `refused_at_ms` is cleared. A changed cluster, project, node, role or root starts a new binding (`bound_at_ms = now`); otherwise `bound_at_ms` is kept.
- **`write_refused`.** It validates the same way and upserts `refused_at_ms = now`. For the same target, `last_success_ms` is kept. A changed target, or a first contact, gets `last_success_ms = NULL`. The row is created even when no success came before, so a node whose first sync after the upgrade is refused fails closed (`LeaseState::Refused`).
- **`read`.** It never writes: without the table the answer is `None`. It returns the row only when both the identity and the canonical root equal the given ones, so a moved or copied checkout is unbound until the next `write_success`.
- **`read_recorded`.** It never writes and returns the most recently bound row, unverified. Use it for `status` texts only (for example, "bound to another root"), never to admit data.
- **`Binding::lease`.** It returns `Refused` if `refused_at_ms` is set (a refusal wins over the clock). Otherwise it returns `Live` if `now - last_success < lease_ms`, else `Expired`. No success counts as `Expired`.
- Times are milliseconds on this node's clock, passed in by the caller.

## What the later rounds must use or do

| Round | Must |
|---|---|
| R02 (reader) | Read the binding only with `ax_db::replication_binding::read(pool, offline_identity, canonical_root)`. Pass the offline identity the store is keyed by and the canonical root `ProjectKey::local_alias` holds. Map `LeaseState::{Expired, Refused}` to the `source_revoked` detach. Convert `learnedMemory.replication.leaseDays` with `DAY_MS`. With no binding (`None`), the lease does not apply (decision 5) |
| R04 | `status` `replication: {cluster, project, role, lease}` from `read`, plus `lease.as_str()`. The "bound elsewhere" warning may use `read_recorded`. The warning for a host project id that differs from `Binding::project_id` uses the remote host's id as the surface passes it |
| R06 (writer) | Build `BindingTarget` only from the validated `ServerConfig` (`cluster_id`, `node_id`, `role` mapped to `BindingRole`, `ProjectRegistration::id`) plus the project's own offline identity and canonical root, never from request input. The identity reader that creates the identity is `ax_memory::offline::project_identity`; the read-only key is `project_metadata` `offline_project_id`. Call `write_success` after each successful sync or publish, and `write_refused` on HTTP 401 or 403 from the primary. Other errors write nothing |
| R07 | See the next table. Use `ax_capability` `affected` and `sweep` as tabled. Add `sweep` (not `affected`) to `LEARNED_MEMORY_AUDITED` (`[&str; 7]`). Keep `LEARNED_MEMORY_READ_ACTIONS` unchanged |

## Tests that fail until their round lands

| Round | Test | What it needs |
|---|---|---|
| R07 | ax-mcp `capability_coherence.rs` `parity_mappings_are_served_and_deferred_actions_are_not` (tabled actions are in the schema enum) | `affected`, `sweep` appended after `list` in the `ax_learned_memory` schema enum (`tool_schemas.rs:370`) |
| R07 | ax-mcp `remote/tools_rest.rs` `openapi_operations_follow_the_registry` | The GET `action` enum is the registry's reads (`read_actions`), which now end with `affected`, while `LEARNED_MEMORY_READ_ACTIONS` stays unchanged (plan). Change the expectation to `LEARNED_MEMORY_READ_ACTIONS` followed by `affected`. A GET of `affected` is correct: it reads and is gated by the admin grant. `tools_rest.rs` is in no round's file list, so R07 must take it |
| R07 | ax-cli `instructions_cli_tests.rs` `every_command_the_instructions_name_is_in_the_clap_tree` | The generated Learned Memory base part now names `ax learned-memory affected` and `ax learned-memory sweep` (both are outside `TRAINING_ACTIONS`). They need clap subcommands. Add both to the test's expected list |
| R07 | ax-mcp `tools.rs` / `remote/server.rs` audit tests over `LEARNED_MEMORY_AUDITED` | `sweep` audited; `affected` must not write an audit row |

## Not owned by any round, but affected (R07 should take these, or R10 records them)

- **Client scope mismatch.** `crates/ax-mcp/src/remote/server.rs:2296` gives `memory:write` to every call for which `learned_memory_admin(args)` is true, so `affected` needs `memory:write` there. The registry's derived scope is `memory:read`. The server's answer is stricter, so it fails closed. The plan keeps `remote/server.rs` untouched, so either R07 takes that line (scope from the registry action's `writes_state`) or R10 records the stricter scope as a deliberate difference. For the same reason, `audited_admin_write` (`server.rs:2188`) counts a refused `affected` as an admin write for the `denied` audit row. That is harmless (action name and project only), but it is not a write.
- `crates/ax-mcp/src/event_source.rs:123`: `affected` (and `sweep` with `dryRun: true`) should be counted as reads.
- `crates/ax-policy/src/instructions/sections.rs`: the seeded CLI examples have no arguments for the new actions. Add `("affected", "<source-id>")` and `("sweep", "--dry-run")` to `CLI_EXAMPLE_ARGS` (`[_; 12]`), `"sweep"` to `MCP_DRY_RUN` (`[_; 4]`), and optionally an `ACTION_NOTES` line for each ("ids only, never text"; "the model step is deferred (OD-26)"). Until then the seeded text says `ax learned-memory affected` with no source id. The clap check still passes, because it stops at the subcommand.
- `crates/ax-mcp/src/admin_tool.rs` `known_action` picks up `affected` and `sweep` from the registry automatically.
- `docs/PARITY.md` lists no per-action rows and no deferred sections, so it should not change. The boundary regeneration (`AX_UPDATE_GOLDEN=1`) confirms this.

## Test assertions changed outside the plan's R01 file list

Count-only changes, because no later round owns them and the new deferred section alone makes them fail:
- `crates/ax-mcp/src/capabilities.rs` `discovery_reports_deferred_sections`: the id list gains `learned_artifact_replication`.
- `crates/ax-cli/src/commands/capabilities_cmd.rs` `the_summary_names_every_deferred_section`: 5 → 6.
- `crates/ax-admin/tests/learned_memory.rs` `discovery_goes_through_the_proxy_for_a_reader`: 5 → 6. The admin web UI draws deferred rows from discovery, so it needs no change.
