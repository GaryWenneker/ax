# P04-C01 re-audit (independent)

Scope: `git diff 3d38b2c1 53d3a069 -- crates` (P04-C01-R01), the P04-R05 audit (F01–F09), OD-14, OD-15, SPEC P04, threats T7 and T12. I only read the code. Nothing was built or run. I ignored ax-web and ax-desktop-client.
ax: no MCP tools and no `ax` CLI in this session → `AX: UNPERSISTED`. I wrote no offline events because this file is the only one I may write.

## Findings

| id | file:line | statement | failure scenario | sev | new? | fix |
|---|---|---|---|---|---|---|
| P04-C01-F01 | ax-usage/src/offline.rs:758 (`record_submitter` before `publish_bytes`) | The submitter row is written before publication and stays when publication fails (`Collision`). "Latest remote upload wins" is keyed by event id only. | A remote `memory:write` client that knows the id of a pending event uploads different bytes under that id. It gets `event_id_reused`, but the row now says "remote writer". The local or admin event, for example a `spec.created`, then gets `Unauthorized` and is never retried. This is integrity DoS only, with no escalation. Ids are UUIDs, so the attacker must learn the id first. | P4 | new | Write the row only on `Published`. Never overwrite a row for an id already in `pending/`. Alternatively key the row by `(event_id, content_hash)`. |
| P04-C01-F02 | ax-memory/src/offline.rs:190 (`submitter_denial`, `None => None`) | Two gaps in the import-time check. Grants are stored at upload time, so revocation between upload and a deferred import is not applied. A remote event left pending from before this change has no row and is imported as Local (the transitional rule). | A client's token is revoked while its upload waits on `depends_on`. The later preflight sync still applies the event. T12 asks for the permissions in force at import. | P4 | new (transition recorded in R01 "decided") | Store the principal or client id and re-resolve its grants at import. Drop the transitional rule after one release, or mark legacy remote rows at upgrade. |
| P04-C01-F03 | ax-offline/src/config.rs:723 | Invalid JSON in `ax.json` or `~/.ax/config.json` now forbids every transport. F06 asked for this only on read errors. `config::load` still treats the same file as "offline defaults used". | A merge-conflicted `ax.json` blocks offline publication (BLOCKED) and offline import. Preflight then tells agents that MCP, CLI and REST are forbidden too. The reason shows only in `ax status` warnings. | P4 | new | Keep fail-closed, but put the warning in the preflight `<ax_transports>` line and in `ax_offline status`. Make `config::load` agree. |
| P04-C01-F04 | ax-offline/src/config.rs:832 (`cached_transports`) | The cache key is mtime plus size. | On a coarse-mtime filesystem, an edit of the same size within the granularity (`{"mcp":false}` → `{"cli":false}`) keeps the old settings until the next change. | P5 | new | Add a content hash or inode/ctime, or bound the cache age. |
| P04-C01-F05 | (carried) | MCP `ax_status` has no transports section. Override and pruning of `offline_submitter:` rows are carried to P05. | Reporting gap only. CLI `ax preflight` shares the MCP preflight, so it shows the notice. | P5 | carried | P05 as recorded. |

### F01 bypass hunt (no bypass found)

- **Remote server.** Both `handle_request` branches of `post_request`, the spawned mutation task and the inline one, run inside `with_submitter`. The tool path `dispatch → call_tool → offline_tool` spawns no task, so the task-local holds.
- **Other entry points.** `import_submitted_from` is reached only through `ax_offline import`. The stdio server and the local daemon (127.0.0.1 with a token) default to Local, which matches the trust of a project owner.
- **Waiting events.** Every later import (preflight, `ax offline sync`, `ax_offline sync/retry`, `authorize_destructive`) goes through `DbImporter::permitted`, and `FullImporter` delegates to it. So a remote event that waits keeps its row.
- **Event ids.** The row key equals the body's `event_id`, because validation requires `event_id == file stem`. A row that cannot be read denies.
- **Event-type mapping.**
  - `ax_spec_*` are NotRemote and are denied.
  - `context.updated` needs `context:read`.
  - Session and turn events need `preflight:read` plus `memory:write`.
  - `plan.step.*` and `plan.completed` only write memory notes, which I checked in `new_memory`.
  - The bypass for a project admin without a client token matches its online `ax_specs save/import/plan`.
- **Reusing an id.** An id cannot inherit Local: the row is written for every valid id before publication. An earlier receipt is reused only when it has the same hash and is not deferred.

### Other original findings

- **F02 (scope per OD-15).** Enforcement is in place: `Spool::publish` and `publish_bytes` refuse, and so do `sync_offline_with`, `sync_inner` (no spool, no snapshot, no prune), `import_submitted_from` and `ops::upload`. I found no direct writes to `pending/` that bypass `publish_bytes`. Reporting is in place: the preflight notice and `transports` key (default compact), `ax status` text and JSON, `transportRefusal`, and `import.status = "forbidden"`. Instructions: `CONFIGURED_TRANSPORTS`, the bootstrap line and the workflow note.
- **F03.** An unrecognised exit 1 is now `Internal` (stop). Guard texts map to `PolicyDenied`. Only a spawn error, 127, "command not found", busy and "not initialized" fall through.
- **F04.** The flags now map to `turnId` and `externalChatId`, gated by the schema. Otherwise the call exits 9. `register_chat_session` reads `externalChatId`.
- **F06.** NotFound gives the defaults. Any other read error gives `deny_all` with a warning (see F03 above for the extension to parse errors).

## Compile, clippy and tests (read only)

I found no definite error. I checked these points:
- **Serde.** The internally tagged `Submitter` has a struct newtype variant, which is valid.
- **Exhaustiveness.** `online_equivalents` covers all 24 `EventType`s. The only exhaustive `SpoolError` match is in `writer.rs`, which is updated. Other matches use `other =>`.
- **New field.** `SyncResult.refusal` is set in all 4 literals.
- **Task-local.** `try_with(Submitter::clone)` is valid, and `TaskLocalFuture` is Send.
- **Closures.** The `&dyn Fn(&str)` coercions in `server.rs` and the test compile. The annotated `&str` closure parameter is higher-ranked.
- **Mutex.** The `MutexGuard` in the `if let` drops before the second `lock()`, so there is no deadlock.
- **`ax status` types.** `AxCommand.path` is a `String`, and `AxCommandSource` is Copy, Serialize and snake_case.
- **Dependencies.** No new Cargo dependencies are needed: ax-offline already depends on ax-capability, ax-usage on ax-memory, and ax-cli on ax-installer and ax-mcp.
- **Clippy.** The type aliases avoid `type_complexity`, and `file_stamp` is private, so `result_unit_err` does not apply.

Tests:
- The bootstrap has 11 lines, within the limit of 15. `ax status` is a registered native, so the code-span test passes. The domain and host checks pass.
- The existing `bad_transport_settings…` and exit-code tests still match.
- Tests that may depend on the machine guard against `~/.ax/config.json`. The CLI tests isolate HOME.

## Regressions

- **Local sync without a configuration.** Behaviour is unchanged: two `stat` calls per publish or import.
- **Preflight with the defaults.** No line is added and no `transports` key appears.
- **Malformed `ax.json`.** This now fails closed (F03 above).

## Acceptance

| criterion | result | basis |
|---|---|---|
| Core operations work without MCP | PASS | `ax tool` and the spool; CLI preflight shares the preflight implementation |
| Permitted REST works without CLI | PASS | Unchanged |
| No policy bypass | PASS | F01 fixed: remote grants are checked at every import. F02 is enforced per OD-15. F03 fails closed. Residuals are P4 |
| IDs survive transport changes | PASS | F04: `turnId` and `externalChatId`; otherwise exit 9 |
| Uncertain writes reconciled | PASS | Unchanged |
| Permitted pending operations sync without duplicates | PASS | Unchanged; a forbidden transport leaves events pending, untouched |
| Inaccessible storage reported honestly | PASS | `TransportForbidden` is BLOCKED (`prohibited`), import shows `forbidden`, and `transportRefusal` is reported |

## Verdict

**PASS.** There is no P0–P3 finding. Original findings F01, F02 (within OD-15), F03, F04 and F06 are fixed. F05, F07, F08 and F09 are carried to P05. The new findings are P4/P5 (C01-F01..F05).
