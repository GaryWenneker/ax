# AX Resilient Memory: implementation report (I.7)

2026-12-03, branch `feat/resilient-memory` (8 commits over `main`, about
16,800 lines added in 96 files, 33 removed). Written for the owner and the
next agent. Every claim points at a file, a test or a measurement; what did
not run says so.

## 1. Executive summary

An agent that cannot reach ax through MCP or the CLI now writes its memory,
sessions, turns, specs, plans and progress as JSON events in
`.ax/offline/`. ax validates and imports them once, through the same code as
online writes, keeps everything it cannot apply, and asks a person before
anything destructive. It is implemented on the slim build and the headless
admin, tested at crate level (1103 tests in the four core crates, all green),
documented on the site, and fast (idle preflight check p95 0.50 ms). It is
not verified: the spec is a draft, and nothing ran end to end on a built ax.

## 2. Scope

The request's phases A to I (72 steps). Out of scope by rule: the old ax
(`ax-web`, `ax-desktop-client`); a changelog or per-version page.

## 3. What was implemented

Protocol v1 with 24 event types, the spool, the transport ladder, the
recovery engine, the import into memories, sessions, turns, specs, plans and
working context, the context snapshot, manual resolution, triggers, remote
upload, metrics, client reports, the `ax offline` commands, the opt-in
`ax_offline` MCP tool and the ax-admin Offline & recovery page.

## 4. Architecture

[SPEC.md](SPEC.md) section 1 maps every component to its crate. The core
(`ax-offline`) has no database dependency; it reaches the store through the
`Importer` trait, implemented in `ax-memory` and extended in `ax-usage`.

## 5. Protocol

SPEC.md sections 2 to 6: envelope, identifiers, ordering per stream, atomic
and marker publication, receipts, conflicts. JSON Schemas ship in every spool.

## 6. Data and migrations

Two tables (`offline_applied`, `offline_id_map`), added by the normal
migrations; authorizations of destructive events in `project_metadata`. No
second authoritative store: the spool is a queue, the database decides.

## 7. Security

Untrusted input throughout: size, depth and string limits, path and symlink
checks, project check, credential detection (the value is never shown or
copied), instruction-like text stored as data and flagged, destructive
events gated on a person's authorization of exact bytes, write keys limited
to status and import remotely. Tested in H.1 and H.2.

## 8. Reliability

Every state change is a rename or a no-clobber link; claims expire; receipts
make a lost acknowledgement harmless; a store failure defers instead of
dropping. Tested in H.3 and H.4.

## 9. Observability

`ax offline status`, `doctor`, metrics in `sync-state.json` with rate-limited
logging, client reports shown as last known or UNKNOWN, the admin page with
filters and redacted diagnostics.

## 10. Configuration

`"offline"` in `ax.json` or `~/.ax/config.json`, one range table, values
checked before a save, `ax offline config` and the admin settings card.

## 11. Key decisions

SPEC.md section 9: one opt-in MCP tool instead of six; UI in ax-admin;
conflicts always wait for a person; CLI availability shown as UNKNOWN; no
CLI startup trigger; slim and headless only.

## 12. Tests

130 Rust tests written for this feature (plus 1 ignored benchmark) in
`ax-offline`, `ax-memory/tests/offline_import.rs` and
`ax-usage/tests/offline_*.rs`; `ax_offline` tests in `ax-mcp`; 8 web UI model
tests and a page test. Last runs: 1103 of 1103 (ax-offline, ax-db,
ax-memory, ax-usage), ax-mcp 461 of 461 lib (595 of 596 in one full run, a
flaky test outside this feature), web UI 501 of 501.

## 13. Benchmarks

[PERFORMANCE.md](PERFORMANCE.md). The benchmark found that every idle
preflight flushed a metrics file; fixed, p95 13.0 ms to 0.50 ms.

## 14. Documentation

Site: `guides/offline-memory.md` (new), `guides/memory.md`,
`guides/remote-admin.md`, `reference/cli.md`, `reference/mcp-server.md`;
README; `protocol.md` in every spool; this folder.

## 15. Compatibility

The offline guide's compatibility table: macOS tested, Linux and Windows
expected but not run, network file systems limited.

## 16. Migration

Automatic for databases and spools; `ax upgrade` refreshes unedited agent
instructions once per version; an edited rule file needs the offline
paragraph by hand. See the guide's Migration section.

## 17. Not testable here

A power loss under a file-only writer; a real full disk; older ax clients
against this server.

## 18. Incomplete

C.8, E.6, F.7, H.5 and I.8 are partial; A.6 to A.8 await approval. The
built binaries passed 28 of 28 end-to-end checks and 4 of 4 browser tests,
not yet mapped to the 76 scenario ids. That run found five bugs, all fixed,
and one open gap: unresolved-project events can never be imported. [ACCEPTANCE.md](ACCEPTANCE.md) lists what
closes each gap.

## 19. Risks

- Events written before an agent knew the project id stay unimportable
  until a way to assign them exists.
- Throughput is low in debug (about 41 events/s): a large backlog takes
  minutes to drain, though preflight stays bounded.
- Windows relies on profile permissions, not file modes.
- One flaky `ax-mcp` test of unknown cause could hide a real regression.

## 20. Release readiness

[PLAN-I.md](plans/PLAN-I.md) I.8. In short: the branch merges cleanly into
`main`; nothing was built, packaged, tagged or published; that needs the
owner's authorization.
