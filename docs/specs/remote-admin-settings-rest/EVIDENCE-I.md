# EVIDENCE: Slice I, review of received rules and skills

Spec: `SPEC-I.md` in this folder, approved by the owner on 2026-11-29. Date of the runs: 2026-11-29, macOS, worktree branch `feat/remote-admin-settings-i`.

During this slice the owner asked to work out all remaining code and to test later himself. From here on the long runs (release build, headless build, repeated browser runs) are left out; what ran is listed below.

## What was built

| Part | Where |
|---|---|
| The review details and the snapshot check, shared | moved from `crates/ax-web/src/policy.rs` to `crates/ax-policy/src/review.rs` (`pending_details`, `verify_pending_snapshot`) |
| `ax_policy_review`: list, show, approve, reject | `crates/ax-mcp/src/remote/policy_review.rs`, wiring in `remote/server.rs` |
| The **Review** section in the admin | `reviewModel.ts`, `pages/settingsReview.tsx` |

## Deviations from the spec

1. **Unreadable staged files are listed.** The Command Center's queue silently leaves out a staged file that is not a valid rule or skill. The tool returns those under `invalid` with the reason, and the admin shows them; found when a test rule of mine was invalid and the queue looked empty.
2. **Where the section is.** The spec said "under Rules and skills". It is a section of the Settings page, next to Policy, like the other parts of this work.
3. **The link from the Replication card** to the review was not built; the card still says "review needed".
4. **Reject compares the received text only**, as the spec says; approve compares the active text too.

## Runs

| Layer | Command | Result |
|---|---|---|
| Command Center after the move | `cargo test -p ax-web` | 359 passed, 0 failed |
| Policy crate | `cargo test -p ax-policy` | 400 passed, 0 failed |
| MCP unit tests | `cargo test -p ax-mcp --features replication --lib` | 377 passed |
| Remote server | `cargo test -p ax-mcp --features replication --test remote_admin --test remote_mcp` | 38 and 19 passed (1 new) |
| Admin UI, unit | `npm test` | 276 passed (7 new) |
| Types | `npm run typecheck` | clean |
| Lint | `cargo clippy -p ax-mcp --features replication --tests -- -D warnings` | clean before the last UI change; not rerun after |
| Browser story, debug build | `tools/ax-admin-e2e.sh` without the focus-light step | 25 of 25 passed, once |
| Mutation | `python3 tools/remote_admin_settings_mutants.py "I: "` | 15 of 15 killed (a first run in the background reported seven build failures; the same mutants built and were killed in the foreground) |

## Not covered

- No release build, no headless build, no second browser run.
- A skill in the queue, and a rule and a skill with one id, were not exercised; every test used a rule.
- An item received through a real replication was not used; items were staged as files.
- Two reviewers deciding at once.
- No independent verification, nothing on Windows or Linux.
