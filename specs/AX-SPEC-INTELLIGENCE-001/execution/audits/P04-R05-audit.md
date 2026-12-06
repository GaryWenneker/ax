# P04-R05 audit: integration, security, regression, specification

Scope: `git diff 121c8462 3d38b2c1 -- crates` (P04-R01..R04), SPEC P04, section 0.1 and section 3, P04 plan decisions 1–6, OD-14, threats T7 and T12. I only read the code. Nothing was built or run.
ax: MCP not connected and no `ax` CLI → `AX: UNPERSISTED`. I wrote no offline events because the auditor may write only this file.

## Findings

| id | file:line | statement | failure scenario | sev | fix |
|---|---|---|---|---|---|
| P04-R05-F01 | ax-memory/src/offline.rs:793 (`denied_now`); ax-usage/src/offline.rs `FullImporter::permitted`; ax-mcp/src/offline_tool.rs:121-137 | The import-time re-check, which OD-14 names as the T12 control, checks only foreign memory paths. It does not know the uploading principal or its tier. | A remote client with only `memory:write` calls `ax_offline import` with `spec.created`, `spec.updated`, `plan.created`, `plan.updated` or `context.updated` events. `FullImporter` applies them. `ax_spec_*` is `NotRemote` and `ax_session` is the Context tier, so the transport bypasses the tier. | **P1** | Pass the caller's remote tier into `import_submitted_from` and `FullImporter`. Deny with `Unauthorized` every event type whose online capability that tier may not write. Add a remote-upload test. |
| P04-R05-F02 | ax-offline/src/config.rs `load_transports`, resolve.rs `resolve`, writer.rs `persist_via` | The `transports` configuration, the resolver and the `Probe` are a library with no production caller. No production `Probe` exists, so the CLI is not detected outside PATH. Generated instructions and protocol.md never render the configuration. Import and `Spool::publish` ignore `transports.offline`. | `~/.ax/config.json` sets `{"transports":{"mcp":false}}` or `{"offline":false}`. Agents keep using MCP or writing `.ax/offline/pending/`, and ax imports what they write. The configured prohibition has no effect anywhere. | **P2** | Wire it in: preflight and `ax status` report the resolution, seeded instructions list forbidden transports, publish and import refuse when offline is forbidden. Otherwise record an owner-approved exception that defers this to P12. |
| P04-R05-F03 | ax-offline/src/transport.rs ~228-262 (`from_cli_exit` → `from_cli`) | An exit 1 whose text is not recognised is classified `Unavailable`, which means fall back. | `ax policy guard` exits 1 with `<rule>: <msg>`, and a write-grant denial has its own text. Neither matches the markers, so the chain continues to REST or the spool and the refusal is bypassed (T7). The documented `Internal` stop never happens on the CLI. | P3 | Fail closed. For a write, classify an unrecognised exit 1 as `Internal` (stop). Keep `Unavailable` only for spawn errors and the known "not initialized" texts. Alternatively give guard refusals exit 8. |
| P04-R05-F04 | ax-cli/src/commands/tool_cmd.rs `forward_id`; ax-mcp/src/tools.rs:5654 | `--turn` and `--agent-chat-id` are inserted as `turn` and `agentChatId`. No write tool reads either key, and `turn` is a recall filter. | `ax tool ax_remember --turn T` drops the id without any message. `ax tool ax_recall --turn T` silently narrows the results. The ids do not survive the move from MCP to the CLI. | P3 | Map each flag to the key every tool really reads (`turnId`, the session binding), or refuse the flag for tools that take no such id. |
| P04-R05-F05 | ax-offline/src/spool.rs:293-305 | `protocol.md` is only ever created (`write_new`), never refreshed. | Existing spools keep the old instructions: "use offline when MCP and CLI are unavailable", with no mention of REST, BLOCKED or `unauthorized`. | P4 | Version the template and refresh the managed file. |
| P04-R05-F06 | ax-offline/src/config.rs `read_transports` | A config file that cannot be read silently yields the defaults, with every transport permitted. | A machine file that is unreadable (permissions) loses its prohibitions, and no warning says so. | P4 | Warn, and apply `deny_all` on any read error other than NotFound. |
| P04-R05-F07 | ax-offline/src/validate.rs:271-288; ax-memory/src/offline.rs `activity_tx` | `created_at` is clamped only toward the future. Any time from 2000 onward is accepted, and sessions keep `MIN(created_at)`. | A forged event backdates a memory or session by years. That changes recency ranking and "after cutoff" context selection. | P4 | Bound the time below by the spool, manifest or stream creation, or rank by `applied_at`. |
| P04-R05-F08 | ax-mcp/src/tools.rs `operation_status` (memory lookup) | Any memory whose id equals the operation id counts as `committed`. | A memory id passed by mistake as an operation id reports `committed`, so a needed retry is skipped. | P4 | Require a ledger row, or a memory created by `remember_operation`. |
| P04-R05-F09 | ax-memory/src/offline.rs `remember_operation` | Two behaviour changes compared with `remember_with_id`: session and turn are stored as `''`, and a tombstoned id is now an error. `committed` in `lifecycle` drops after a prune. | Small differences in queries and counts. | P5 | Note them in the release notes and keep `NULL` parity. |

Compile and type check (reading only): I found no definite error. I checked these:
- every new `Failure`, `Transport`, `Decision` and `ReceiptStatus` arm, and that no other workspace match exists (ax-policy has its own `Transport`);
- `Permissions` literals;
- the Cargo.lock entry for `ax-offline → ax-capability` (no cycle);
- re-exports (`ErrorCode` through `ax_remote_client::capability`, the `ax_mcp::transport` constants);
- helper visibilities (`pub(crate)` from the binary root, `stamp_current_turn`, `now_ms`);
- the `ledgered` bound against the `async fn` items;
- the partial move of `outcome.result`;
- `begin_with`;
- the `RegisterSession` `Default`.

I found no clippy issue certain to fail `-D warnings`.

Tests: the new assertions match the code. That includes the compatibility table, where the "agreeing" list `config_invalid, permission_denied, storage, timeout` holds, the exit codes 3, 9 and 1, and the error data on the stdio wire. The tests that changed with the behaviour (spool fallback with REST, reference texts, the credential-refusal hardening test) were updated. The model text of errors is unchanged (`Error: <msg>`).

Secrets: credential refusals name only the field path. Configuration warnings name keys, never values. No value reaches the error data.

## Open point: no production caller of `resolve` or `persist_via`

This is a real gap against P04.A–C, and I rate it P2 (F02).
- Steps A–C ask ax to *implement* a configurable order and to *detect* the permitted transports.
- The library does both correctly. Its tests prove that a forbidden transport is never probed and that refusals stop the chain.
- But the agents, which are the real clients, follow generated text that never consults the configuration. No component of ax acts on it either.
- The guarantees that do hold in practice come from code that existed before P04 or from P04's surfaces: taxonomy exit codes, error data, the operation status lookup and import fidelity.

It is not P1 for two reasons. Nothing that worked before was weakened. And prohibitions by the MCP host or remote tiers are still enforced where they lived before.

## Acceptance criteria

| criterion | result | basis |
|---|---|---|
| Core operations work without MCP | PASS | `ax tool` with taxonomy exits, the offline spool, the resolver's CLI and offline routes |
| Permitted REST works without CLI | PASS | The REST intelligence route with its taxonomy and compatibility statuses; resolver REST-only scenario. Only `ax_intelligence` has a REST mapping, and the other capabilities are exceptions under section 3 |
| No policy bypass | **FAIL** | F01: remote upload reaches `NotRemote` writes. F02: the transport configuration is inert. F03: a CLI refusal falls through in the library |
| IDs survive transport changes | PASS (partial) | Import keeps `created_at`, session, turn and `agent_chat_id`, and the operation ids are stable. F04: the CLI `--turn` and `--agent-chat-id` flags are not effective |
| Uncertain writes reconciled | PASS | `Reconcile` disposition, the ambiguous copy spooled under the same id, `ax_remember action=status` and `ax offline status --operation`, `after_reconcile` |
| Permitted pending operations sync without duplicates | PASS | The ledger and `ONLINE_CONTENT_HASH` dedupe; restart and duplicate scenarios; `Unauthorized` events are not retried |
| Inaccessible storage reported honestly | PASS | `UNPERSISTED` or `BLOCKED` modes; the credential refusal reported as `prohibited`; lifecycle counts |

## Verdict

**FAIL.** There is one P1 (F01), one P2 (F02) and two P3 findings (F03, F04). Remediate them at the phase boundary before P04 closes. F02 may instead be closed by an owner-approved exception that moves the wiring to P12.
