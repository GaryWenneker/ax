# Evidence: unified session lifecycle

Status per defect and per acceptance scenario. "Reproduced" means seen on the headless ax
2026.3.0 that was installed before this change, in temporary projects with a separate
`AX_USAGE_DB`. "Fixed in code" means the change is written but has not yet been compiled
and run. "Validated" means `cargo test` and `scripts/test-session-lifecycle.sh` passed
on a new headless build (ax 2026.3.0 (headless), built 2026-12-02 with `slim/build.sh native`).

Test runs on 2026-12-02: ax-usage, ax-mcp, ax-installer and ax-policy (all suites pass,
including 63 session tests), ax-cli headless (308 unit tests and all integration suites
pass), ax-admin model tests (33/33) and `tsc --noEmit`, and the end-to-end script
(29/29 checks). On the owner's own project, `ax sessions doctor` lists 618 older sessions
that only older records know (D4 in practice); they are left for the owner to repair.

## Defects

| # | Defect | Reproduced | Root cause | Fix | State |
|---|---|---|---|---|---|
| D1 | `ax session start` session not listed | Yes: `session start` then `sessions list` gave total 0 | No session record of its own; sessions were inferred from notes, MCP index or activity rows | `ax_session` registry; `session start` registers before anything else | Validated |
| D2 | `ax sessions get` says not found | Yes: "session not found" right after start | Same as D1 | `get` reads the registry first | Validated |
| D3 | Completed sessions disappear | Yes: a session with an objective vanished after `ax session end` | `end` mapped to `ax_session clear`, which deletes the notes row the session was inferred from | `end` sets `completed` in the registry; notes stay | Validated |
| D4 | Turns on disk not shown | From source: turn counts came from pruned stores (7-day MCP index, 180-day activity log); `.ax/cli-turns/` snapshots were never read | Turns had no record of their own | `ax_session_turn` with sequence numbers; `doctor`/`repair` read the snapshots | Validated |
| D5 | CLI counted as degraded without MCP | From source: seeded agent text and the MCP server instructions equate "MCP unreachable" with `Mode: DEGRADED` | Wording in `ide_seed.rs`, 14 templates and `tools.rs` | `Mode: CLI` for a transport change; `DEGRADED` only when the CLI fails too; `ax doctor --capabilities` | Validated |
| D6 | Windows `ax` installed but not on PATH | Logic reproduced with pwsh on macOS: a one-entry user PATH came back as a string and was joined without `;` | PowerShell unrolled the one-item array in `install-slim.ps1` and `install-admin.ps1`; the current session's PATH was not updated | `@(...)` at every caller, session PATH update, fallback instructions, executable discovery order | Fixed; installer suites pass on macOS; not run on real Windows |

## Acceptance scenarios

Each runs in `scripts/test-session-lifecycle.sh` (CLI only). Unit tests that cover the same
rule are listed where they exist.

| # | Scenario | Covered by | State |
|---|---|---|---|
| 1 | Session without an objective | e2e 1; `session_registry` test: listed without objective | Pass |
| 2 | Immediately in list and get | e2e 2 | Pass |
| 3 | Turn without working context | e2e 3 | Pass |
| 4 | Exactly one turn | e2e 4; test: sequence and no duplicates | Pass |
| 5 | Turn memory id | e2e 5 | Pass |
| 6 | End the session | e2e 6; test: end keeps turns, idempotent | Pass |
| 7 | Still discoverable after end | e2e 7 | Pass |
| 8 | After restart | e2e 8 (new process per call) | Pass |
| 9 | Recover an unregistered session | e2e 9; `session_recovery` test: recovery with conflict, dry run, times kept | Pass |
| 10 | Recovery twice, no duplicates | e2e 10; test: second repair applies 0 | Pass |
| 11 | Interrupted persistence | e2e 11; test: lost registry update reconciled | Pass |
| 12 | Without MCP | e2e (whole script) | Pass |
| 13 | Interfaces agree | e2e 13 (list vs get); CLI and MCP share one engine (`invoke_shared_tool`) | Pass |
| 14 | Concurrency and project isolation | e2e 14; tests: 8 concurrent begins get 1..8, project isolation | Pass |
| 15 | Replay in a new chat | e2e 15 | Pass |

Replication: `replication::tests::session_registry_replicates_once_and_is_not_echoed`
(pass). ax-admin: `memoryModel.test.ts` (33/33 pass) and `tsc --noEmit` (pass).
