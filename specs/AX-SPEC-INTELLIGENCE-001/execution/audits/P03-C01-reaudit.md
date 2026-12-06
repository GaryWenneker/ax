# P03-C01 focused re-audit

Auditor: general-purpose subagent, separate context (L5, OD-03). Read-only, static. Scope `50819032..f4be0b18 -- crates site`.

**Verdict: PASS to the boundary.**
- All five findings that blocked R05 (F01, F02, F03, F04, F06) are closed.
- F05, F07–F10, F12, F14 and F15 are closed. F11 is a partial, accepted deferral (signed stamps go to P05.F/P14.A). F13 is an owner decision. F16 was closed by the R04 tests.
- No P0–P2 defects, no compile errors found by reading, and no path that deletes or truncates user content.
- The merge resolution in `seed_marked_file` was confirmed correct.
- Remote gating holds: a `remove_internal` call that is not a dry run is a write (`share:write`, admin-mutating, project-only); a non-boolean `dryRun` fails closed.

## New findings

| ID | Path | Finding | Class | Blocking |
|---|---|---|---|---|
| P03-C01-F01 | seeding_cmd.rs:305-337 vs tools.rs:3292-3303 | `ax configure --remove-internal` does not reindex the policy (the MCP path does) | P3 | no |
| P03-C01-F02 | managed.rs:248-259; ide_seed.rs:325-357 | `write_shared` follows a symlink to any target outside the project; a dangling link gets a plain, non-atomic write | P3 | no |
| P03-C01-F03 | server.rs:3810-3836 | The remote seeding gating test does not cover `remove_internal` | P4 | no |
| P03-C01-F04 | seeding.rs:1700-1725,1879 | Per-file removal can leave a partial skill bundle; `record_lock` can record the hash of a sibling the user changed (pre-existing in `ensure_inactive`) | P4 | no |
| P03-C01-F05 | workflow.rs:388; templates; instructions_cli_tests.rs:38-82 | Hand-written CLI command sentences remain; the seeded templates are not inputs to the clap checker | P4 | no |
| P03-C01-F06 | cli_only.rs:39-48 | Old Windsurf/Gemini snippets put the lifecycle line after the end marker; placeholder-era development renderings are not fingerprinted | P5 | no |
| P03-C01-F07 | managed.rs:234-246,139 | In CRLF files the separator and block are written with LF only | P5 | no |

Acceptance criteria (static): all PASS. "Generated from shared definitions" has residual C01-F05. "Existing user instructions preserved" carries the note C01-F02.
