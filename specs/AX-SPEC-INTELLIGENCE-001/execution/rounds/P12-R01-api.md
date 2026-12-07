# P12-R01 public API (for R02–R05)

All of these are re-exported from the `ax_capability` crate root.

## Capability

New fields:
- `actions: &'static [ActionSpec]`
- `errors: &'static [ErrorCode]`: the per-tool codes beyond the common set

New methods:
- `action(&self, name) -> Option<&'static ActionSpec>`
- `all_errors(&self) -> Vec<ErrorCode>`
- `const served_remotely(&self) -> bool`
- `rest_route(&self) -> Option<String>`

## Routes and errors

- `COMMON_ERRORS`: Unsupported, Unavailable, Unauthenticated, Unauthorised, Prohibited, Invalid, TimeoutUncertain, Internal.
- Per-tool codes: Conflict on `ax_remember`, `ax_learned_memory`, `ax_spec_plan`, `ax_spec_revise` and `ax_spec_amend`; Disabled on `ax_offline` and `ax_intelligence`.
- `GENERIC_TOOL_ROUTE = "/v1/projects/{project}/tools/{tool}"`
- `CAPABILITIES_ROUTE = "/v1/projects/{project}/capabilities"`
- `OPENAPI_ROUTE = "/v1/openapi.json"`
- `rest_route(cap) -> Option<String>`:
  - the dedicated `rest.path` if the tool has one;
  - otherwise the generic route with `{tool}` filled in, for any tool that is served remotely;
  - otherwise `None`.
  - Cargo features are not checked.

## actions.rs

- `enum RemoteGrant { Read, Write, Admin, NotRemote }`, with `as_str`.
- `struct ActionSpec`, with these fields:
  - `name`
  - `writes: ActionWrites` (Never, Always or ChatState)
  - `remote: RemoteGrant`
  - `idempotent`
  - `cli: Option<&str>`
  - `mcp: bool`
  - `exception: Option<&str>`

  It has `writes_state()`.
- Action tables:
  - `LEARNED_MEMORY_ACTIONS`: 15; `train` is supported on MCP
  - `OFFLINE_ACTIONS`: 14
  - `SPECS_ACTIONS`: 6
  - `SESSION_ACTIONS`: 9
  - `SESSIONS_ACTIONS`: 7
- Exception texts:
  - `ALLOW_UNSUPPORTED_HARDWARE_EXCEPTION`
  - `OFFLINE_IMPORT_EXCEPTION`
  - `OFFLINE_APPLY_EXCEPTION`

## parity.rs

- `ParityTransport { Mcp, Cli, Rest }`.
- `ParityMapping { capability, action }`.
- `ParityBinding` is one of:
  - `Mapped(&[ParityMapping])`;
  - `Command(&[&str])`, which is used for `turn begin` and `turn finish`;
  - `Exception { reason }`.
- `ParityOperation { id, title, mcp, cli, rest }`, with `binding(transport)`.
- `PARITY_OPERATIONS` holds 15 operations:
  - preflight, working_context, sessions, turns, memory, rules, skills, specifications, plans;
  - graph, architecture, learned_memory, discovery (`ax_capabilities`), health, sync.
- Turns are `TURN_EXCEPTION` on MCP and REST.
- Lookups: `parity_operation(id)`, `in_parity_set(capability)`.

## deferred.rs

- `DeferredOperation { capability, action, proposed_cli, step, reason }`, with `message()`.
- `DEFERRED_OPERATIONS`, all on `ax_learned_memory`:

  | Actions | Step |
  |---|---|
  | `models_list`, `models_activate`, `models_rollback` | P09 |
  | `query` | P10 |
  | `benchmark` | P15 |
  | `enable`, `disable` | P13.A |
  | `doctor` | P12.A |

- Lookups:
  - `deferred(cap, action)`
  - `deferred_learned_memory_action(action)`
  - `is_deferred_learned_memory_action(action)`
  - `deferred_by_cli(words)`
- `DEFERRED_ERROR = ErrorCode::Unsupported`.

## Registry changes

- **New entry `ax_capabilities`:** Unlisted, Context tier, `context:read`, never writes, native `capabilities` (which R03 adds), and a dedicated REST mapping `GET` on `CAPABILITIES_ROUTE`.
- **Removed:** `REST_PARITY_REQUIRED`.
- **Retired but kept:** `LEARNED_MEMORY_REST_EXCEPTION`. It is still named by an ax-offline test; R04 deletes it.
- **Native mappings added:**
  - graph, context and search: `node`, `callers`, `callees`, `impact`, `context`, `query`;
  - memory and cache: `memory`, `cache status`, `cache expand`, `cache stash`;
  - policy: `policy match/skill/agents/guard/capture/index`;
  - spec tools: `spec-*` (14 tools);
  - neural tools: `neural *` (19 tools);
  - `agent optimize`.
- **Skipped:** `ax_cost` and `ax_tool_economics`, because there is no CLI command with the same purpose.

## Tests that fail until their round lands

| Round | Test | What it needs |
|---|---|---|
| R02 | ax-mcp `remote/server.rs` `registry_tier_tests::derived_remote_tiers_equal_the_old_literal_lists` | `OLD_CONTEXT_TOOLS` gains `ax_capabilities` |
| R02 | ax-mcp `tests/instructions_transports.rs` | the capabilities route must be served; with intelligence, the OpenAPI expectation changes |
| R03 | ax-mcp `capability_coherence.rs` | the `ax_capabilities` schema and dispatch arm |
| R03 | ax-cli `instructions_cli_tests.rs` | `ax capabilities` in clap |
| R04 | ax-offline `resolve.rs` `a_stated_rest_exception_is_cited_instead_of_no_mapping` | use `rest_route` |
| R05 | ax-policy `reference/rest.rs` `stated_rest_exceptions_are_rendered_with_their_reason` | update the test; the `LEARNED_MEMORY_SECTION` text still says there is no REST route |
