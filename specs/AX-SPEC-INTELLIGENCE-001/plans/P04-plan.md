# P04 plan: interface resolution, fallback and offline operation

Spec: rev 1.1, P04.A–H. ADRs:
- 002: error taxonomy
- 003: REST is `unavailable` without a configured host
- 007: JSON config; the machine decides and the project restricts
- 008: portable project identity

Threats: T7 (denied operation retried over another transport), T12 (offline queue).

Date 2026-12-06. Status: implementation plan under the approved spec.

## Facts this plan rests on (explore map at `8548a23f`)

- **The transport chain is a library no production code calls.**
  - `crates/ax-offline/src/transport.rs` has `Transport {Mcp, Cli, Spool}`, a fixed `PRIORITY`, `Permissions`, `Availability` and `persist()`. A refusal stops the chain, and an ambiguous write is reconciled.
  - `persist()` is reached only through `writer.rs`, whose `Writer` is used only by tests.
  - There is no REST transport, and nothing maps `Failure` to `ErrorCode`.
- **No transport preference config exists.**
  - `ax-offline/src/config.rs` (`"offline"` section; project over user over default; `enabled:false` wins) has no order key.
- **`ErrorCode` is not wired in.** `ErrorCode` (`ax-capability`) has HTTP and CLI mappings, but no error path uses them:
  - The CLI exits 1 on every error (`ax-cli/src/main.rs` ~3704).
  - `ax tool` collapses `isError` (`tool_cmd.rs` ~107).
  - The REST intelligence route maps statuses ad hoc (`intelligence_rest::status_of`).
- **CLI discovery outside PATH exists** (`ax-installer/src/ax_command.rs`), but only the installer and `ax doctor` use it.
- **IDs and timestamps are lost on import.**
  - Offline import sets `created_at` to now for memories, sessions and turns (`ax-memory/src/offline.rs` ~421, ~601).
  - It drops `agent_chat_id`.
  - The offline project id is a random UUID per database. ADR-008 `ResolvedProject` is built only in tests; its wiring was deferred to P12.
- **Only `ax_remember` takes an `operationId`**, and `remember_operation` is not one transaction. No status lookup exists for reconciliation.
- **Import re-checks no permissions** (only enabled, project match, credentials and destructive authorisation). `ReceiptStatus::Unauthorized` is never emitted.
  - T12 is open: remote `ax_offline` status and import are allowed with `memory:write`, but the registry tier is Admin.
- **Capture does not scan for secrets.** `Spool::publish` does not; validation and import reject secrets.
- **The template is out of date.** `ax-offline/templates/protocol.md` does not mention REST.

## Decisions taken in this plan (within the spec; recorded for the audit)

1. **Config key.** The order lives in a new `transports` object in the same JSON files, read by `ax-offline::config`:
   - `{"order": ["mcp","cli","rest","offline"], "mcp": true|false, "cli": …, "rest": …, "offline": …}`.
   - The machine file (`~/.ax/config.json`) decides. The project file may only restrict: remove or forbid a transport, or move one later. It may never enable one that the machine forbids (ADR-007).
   - Unknown keys are ignored with a warning. The default is the spec order.
2. **Prohibition stops the chain.** A transport that is forbidden or not permitted is never tried. These responses stop the chain and are never retried over another transport (T7): `prohibited`, `unauthorised` and `unauthenticated`. `invalid` and `conflict` stop it too.
   - Only `unavailable` falls through.
   - `timeout_uncertain` on a write goes to reconciliation, never straight to a retry.
3. **REST is a transport only with a configured remote host and token.** Otherwise it is `unavailable` (ADR-003). It is used only for capabilities that have a REST mapping in the registry.
4. **Offline import keeps original identity.** It keeps `created_at`, `session_id`, `turn_id` and `agent_chat_id`. The import time is recorded separately.
5. **Current permissions apply at import, not at capture.** A denied event gets the receipt `Unauthorized` and stays pending for review; it is never applied.
   - Remote `ax_offline` import requires the Admin tier, as the registry says (T12).
6. **The project-id mapping for the spool stays as it is.** It uses the per-database UUID plus the `ProjectMismatch` check. Full ADR-008 wiring remains P12, as deferred in P02.

## Rounds

| Round | Steps | Owner files | Content |
|---|---|---|---|
| P04-R01 | A, B, C (resolver) | `crates/ax-offline/src/{transport.rs,writer.rs,config.rs,lib.rs}`, new `crates/ax-offline/src/resolve.rs`; `ax-offline` may depend on `ax-capability` | `Transport::Rest`. A configurable order and permissions from the `transports` config. A `Probe` trait (MCP, CLI via a path resolver passed in, REST from host and token presence). Mapping between `Failure` and `ErrorCode`. A resolver that, for a capability id, returns the ordered, permitted transports that support it (registry `cli`/`rest` mappings). Decisions 1–3. Unit tests. |
| P04-R02 | C, D, E (surfaces) | `crates/ax-cli/src/main.rs` (exit path only), `crates/ax-cli/src/commands/{tool_cmd.rs,offline.rs}`, `crates/ax-mcp/src/tools.rs` (error data and operationId only), `crates/ax-mcp/src/tool_schemas.rs`, `crates/ax-mcp/src/remote/intelligence_rest.rs` | The CLI exits with `ErrorCode::cli_exit_code`; 0/1/2 keep their meaning. `ax tool` maps an `isError` taxonomy code to the exit code. MCP error data carries the taxonomy code. REST status comes from `ErrorCode::http_status` (P02-R05-F05). `operationId` on the remaining write tools that need it, and a status lookup by operation id (`ax_operation` or an `ax_offline status` extension) for reconciliation. Session, turn and agent-chat ids accepted on every transport. |
| P04-R03 | D, F, G (import) | `crates/ax-memory/src/offline.rs`, `crates/ax-usage/src/offline.rs`, `crates/ax-offline/src/{engine.rs,validate.rs,spool.rs}`, `crates/ax-mcp/src/remote/server.rs` (offline gate only), `crates/ax-offline/templates/protocol.md` | Keep the original timestamps and `agent_chat_id` (decision 4). Re-check permissions at import and emit `Unauthorized` (decision 5). Make `remember_operation` one transaction. Admin tier for remote offline import (T12). Scan for secrets at capture as well as at validation. Pending and committed statuses visible in `ax offline status`. The protocol template names REST. |
| P04-R04 | H | tests in `ax-offline`, `ax-usage/tests`, `ax-cli/tests`, `ax-mcp/tests` | Scenarios: MCP prohibited (never tried, no bypass); CLI unavailable (falls back); REST only; all offline (spooled, honest status); restart (pending survives, syncs once); duplicate (same event id twice is applied once); interrupted write (`timeout_uncertain` is reconciled before any retry); exit-code and HTTP mapping tables. |
| P04-R05 | audit | — | Integration, security and regression audit (L5 under OD-03). |
| boundary | — | — | fmt; clippy with and without intelligence (`--all-targets`, every touched crate); tests for ax-capability, ax-offline, ax-memory, ax-usage, ax-mcp and ax-cli; slim checks; default check with `AX_SKIP_WEB_BUILD=1`. Needs the owner's yes. |

R01, R02 and R03 own disjoint files and run in parallel worktrees. R02 and R03 do not call the resolver; R04 wires and tests the scenarios across them. R04 follows R01–R03.

## Acceptance mapping

| P04 AC | Evidence |
|---|---|
| Core operations work without MCP | R01 resolver plus R04 "MCP prohibited" and "CLI only" scenarios |
| Permitted REST works without CLI | R01 REST transport plus R04 REST-only scenario (configured host) |
| No policy bypass | Decision 2; R01 tests; R04 "never tried" assertion |
| IDs survive transport changes | R02 surfaces plus R03 import fidelity; R04 continuity test |
| Uncertain writes reconciled | R02 status lookup plus R01 Reconcile disposition; R04 interrupted-write test |
| Permitted pending operations sync without duplicates | R03 plus the existing engine dedupe; R04 restart and duplicate tests |
| Inaccessible storage reported honestly | Existing `UNPERSISTED`/read-only spool paths; R04 all-offline test |
