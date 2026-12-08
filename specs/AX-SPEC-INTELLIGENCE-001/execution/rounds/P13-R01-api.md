# P13-R01 public API (for R02–R09)

Everything below is re-exported from the `ax_capability` crate root (and so from `ax_remote_client::capability`), unless a path is given.

## New capability `ax_admin`

- `cap("ax_admin", Unlisted, RemoteTier::Admin, ClientScope::AdminGrant, ActionWrites::Never)`, with native `admin` and `actions::ADMIN_ACTIONS`.
- It is the last entry of the admin tier, so `admin_tools()` (the remote `tools/list` order) ends with it.
- It is read-only: `idempotent`, no per-tool error codes. An answer without `governance.stateFile` is a `disabled` state inside the answer, not an `ErrorCode::Disabled` error. If R04 answers it as an error, R04 must add `.with_errors(&[ErrorCode::Disabled])` and update the registry test.
- REST: the generic route `/v1/projects/{project}/tools/ax_admin` (no dedicated route).
- `cli.tool == false`: `ax tool ax_admin` does not reach it. The local stdio MCP server does not serve it, and both actions carry `ADMIN_LOCAL_MCP_EXCEPTION`. This is the only capability that is off the local pipeline without being `RemoteOnly` (tested). A consumer that skips non-local tools should test `!cap.cli.tool`, not `RemoteOnly`.
- New const builder `Capability::without_local_mcp()` (private).

## actions.rs

- `ADMIN_ACTIONS` has two actions:
  - `log`: read, admin grant, CLI `admin log`, local-MCP exception.
  - `governance`: read, admin grant, CLI `admin governance`, local-MCP exception.
- `ADMIN_LOCAL_MCP_EXCEPTION: &str`, re-exported at the crate root.
- `LEARNED_MEMORY_ACTIONS` has 16 actions. `list` is appended last: read, `RemoteGrant::Read`, CLI `learned-memory list`.
- `SEEDING_ACTIONS` has 9 actions, now attached to `ax_seeding` with `.with_actions`. All of them need the admin grant, and none has a native command except as noted:

  | Action | Writes | Idempotent | CLI |
  |---|---|---|---|
  | `list` | no | yes | none |
  | `plan` | no | yes | none |
  | `apply` | yes | no | none |
  | `export` | no | yes | none |
  | `import` | yes | no | none |
  | `remove_internal` | yes | yes | none |
  | `integrations` | no | yes | none |
  | `instructions` | no | yes | `policy sync` |
  | `repair` | yes | yes | `policy sync --fix` |

  `ax_seeding` has no native, so an action's CLI path may now be command words followed by `--` flags. The registry test checks this.

## deferred.rs

- `struct DeferredSection { id, title, step, reason, operations }`, with `message()`. `operations` names the `DEFERRED_OPERATIONS` actions of the same step.
- `DEFERRED_SECTIONS`, in admin order. The reason is `FEASIBILITY_NOT_MEASURED` for every section:

  | Id | Step | Operations |
  |---|---|---|
  | `models_and_approval` | P09 | `models_list`, `models_activate`, `models_rollback` |
  | `evaluation_comparison` | P09/P15 | none |
  | `scheduling` | P11 | none |
  | `learned_routing` | P10 | `query` |
  | `benchmarks` | P15 | `benchmark` |

- `deferred_section(id) -> Option<&'static DeferredSection>`.
- No section id is a capability, an action, a native or action CLI word, or a deferred or unsupported operation (tested). `models` was not usable because `ax neural models` exists.

## Order the later rounds must keep

- R03: append `list` last to the `ax_learned_memory` schema enum and to `ax_mcp::tools::LEARNED_MEMORY_READ_ACTIONS`. The OpenAPI test `openapi_operations_follow_the_registry` compares the GET enum (registry order of the read actions) with that list.
- R03: the `ax_seeding` schema enum becomes `list, plan, apply, export, import, remove_internal, integrations, instructions, repair`.

## Tests that fail until their round lands

| Round | Test | What it needs |
|---|---|---|
| R03 | ax-mcp `capability_coherence.rs` `parity_mappings_are_served_and_deferred_actions_are_not` (tabled actions are in the schema enum) | `list` in the `ax_learned_memory` enum; `instructions`, `repair` in the `ax_seeding` enum |
| R03 | ax-mcp `remote/tools_rest.rs` `openapi_operations_follow_the_registry` | `LEARNED_MEMORY_READ_ACTIONS` ends with `list` |
| R03 | ax-cli `instructions_cli_tests.rs` `every_command_the_instructions_name_is_in_the_clap_tree` | `ax learned-memory list` in clap. The generated Learned Memory section and CLI reference already name it |
| R04 | ax-mcp `capability_coherence.rs` `every_local_registry_entry_has_a_schema`, `every_local_registry_entry_is_dispatched`, and the action-enum loop above for `ax_admin` | skip `!c.cli.tool` (the local-MCP exception) as well as `RemoteOnly`. That file is in no round's file list; R04 must take it |
| R04 | ax-mcp `remote/server.rs` `registry_tier_tests::derived_remote_tiers_equal_the_old_literal_lists` | `OLD_ADMIN_TOOLS` gains `"ax_admin"` last |
| R04 | ax-mcp `remote/server.rs` remote definitions test ("has its own definition but is not RemoteOnly") | if R04 pushes `admin_tool::definition()` into the remote `tools/list`, exempt `ax_admin` (an `Admin`-tier tool with its own definition), because `ToolHandler::tool_definitions(&admin_tools())` has no local schema for it |
| R04 | ax-cli `instructions_cli_tests.rs` `every_native_subcommand_in_the_cli_reference_exists_in_this_build` | `ax admin` (with `log` and `governance`) in clap |
| R09/boundary | ax-policy generated texts (Learned Memory section and references now name `list`; remote note admin count +1; REST grant list gains `ax_admin`) | managed-block version bump per plan decision 10; regenerate goldens with `AX_UPDATE_GOLDEN=1` |

## Not owned by any round, but affected

- `crates/ax-mcp/src/event_source.rs` classifies reads per action. `ax_learned_memory` `list` and `ax_seeding` `instructions` are not yet counted as reads.
- `crates/ax-mcp/src/remote/tools_rest.rs` `input_schema`: until it knows `ax_admin`'s definition, the OpenAPI schema of `ax_admin` falls back to `{"type": "object"}`.
- `crates/ax-mcp/src/capabilities.rs` (R03): discovery should report `ax_admin` on the local MCP surface as not served, with `ADMIN_LOCAL_MCP_EXCEPTION`.
- `crates/ax-mcp/src/remote/server.rs` `seeding_writes`, which feeds `admin_call_mutates` and the client scope: `repair` must count as a write. Plan decision 2 belongs to R03, but the function lives in R04's file, so R04 must make the change.
- REST behaviour: `ax_seeding` now has an action table. A GET with a read action (`list`, `plan`, `export`, `integrations`, `instructions`) is now accepted, and the GET `action` enum in OpenAPI is narrowed to those actions. `Idempotency-Key` follows the per-action `idempotent` above.
