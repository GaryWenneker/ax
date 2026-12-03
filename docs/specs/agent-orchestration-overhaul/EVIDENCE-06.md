# EVIDENCE-06: vendor runtime integration

Spec: [SPEC-06.md](SPEC-06.md) · Plan: [PLAN-06.md](PLAN-06.md)

Status: **in progress.** Slices 06-A, 06-B and 06-C are built. 06-D and 06-E, the review loop and the plan ticks are still to do. No PLAN-06 row is ticked yet. This phase is not production-ready.

## Slices

| Slice | Commit | RED | GREEN | Suites |
|---|---|---|---|---|
| 06-A one trait, twelve operations | `8d9fd771` | The new tests did not compile (no `OPERATIONS`, no `VendorAdapter::execute`). Mutant: the `usage` default returns `Ok` → `the_adapter_has_twelve_operations_and_a_bare_one_supports_none` fails. | Both scenario 1 and 2 tests pass. | ax-orchestrator + ax-mcp: 780 passed, 0 failed. The `--doc` target failed once in that run while a release build ran next to it; the stderr was not kept. Rerun alone: 0 doctests, ok. |
| 06-B catalog detection | `6ac5b9c2` | The test was written after the first version of the code, so RED was shown in three ways: two mutants (matrix vendors left out → panic at `find`; a failing version command not marked `unknown` → assertion at the `kiro` check), and a real defect found by a live run (below), which the extended test reproduced RED before the fix. | `detection_lists_the_catalog_with_versions_and_names_what_it_lacks` passes. | ax-orchestrator, ax-mcp, ax-utils, ax-usage, ax-policy, ax-installer: 1976 passed, 1 failed (the known `a_policy_file_that_cannot_be_removed_is_named`: the container runs as root). Clippy `-D warnings` clean on ax-orchestrator and ax-installer. Slim build ok. |
| 06-C matrix schema, claimed tools, recording script | see git log | `tests/vendor_claims.rs` did not compile (no `check_matrix`, `CLAIMED`, `claims`). Mutants: the matrix of `6ac5b9c2` (free-text sources) → all 4 tests fail; the snapshot without `enforcement` → the run test fails. | 4 tests pass: scenarios 4, 5 and 9. | ax-orchestrator, ax-mcp, ax-utils, ax-usage, ax-policy, ax-installer: 1979 passed, 2 failed — the known root-only `a_policy_file_that_cannot_be_removed_is_named`, and `the_manifest_is_sealed_and_pruned_with_the_snapshot`, which pins the snapshot keys and now lists `enforcement` (rerun: 4 passed), so 1980 passed and 1 known failure. Clippy `-D warnings` clean on ax-orchestrator. Slim build ok. |

## 06-B: what was checked

- **Version commands, from each CLI's own documentation** (read 2026-12-03):
  - Claude Code: `--version`, at https://code.claude.com/docs/en/cli-reference ("`--version`, `-v` | Output the version number").
  - Kiro: `--version`, at https://kiro.dev/docs/reference/cli-commands/ ("`--version` | `-V` | Show version information").
  - Codex (github.com/openai/codex README), Gemini CLI (README; only the in-session `/about`), opencode (opencode.ai/docs/cli) and Cursor (cursor.com/docs/cli redirected to another host, not followed): no version command was found. Their `version_args` stay `None`. The other six catalog entries were not looked up and also stay `None`.
- **Live run in this container** (only Claude Code is installed): `ax vendor detect` lists 28 entries, the 12 catalog CLIs and then the 16 matrix vendors that the catalog does not list (`not in the catalog`). `claude` is reported as `/opt/node22/bin/claude`, `2.1.335 (Claude Code)`, `configured: true`.

## 06-C: what was checked

- **Q6-2.** The six Claude cells with free-text sources (`nativeCustomAgents`, `subagents`, `configImport`, `configExport`, `modelSelection`, `toolRestrictions`) are now `not_verified` with no source. The observation of 2026-11-29 moved to the vendor's `notes`. Claude's `configuration` (was `partial`) and `locationVerified` (was `true`) rested on the same observation, so they are `not_verified` and `false` (D6-4). The notes now name `--append-system-prompt-file`, which the adapter passes, instead of `--append-system-prompt`.
- **What reads those cells:** only the replay gate, which reads `nonInteractiveExecution`. That cell was already `not_verified`, so no behaviour changes. No code reads `locationVerified`.
- **Scenario 5.** `ax vendor capabilities claude`, the remote `vendors` matrix and every run snapshot (`enforcement`) carry `tools: claimed, not verified`. The label is written once, in the matrix. `ClaudeCode.enforced().tools` stays `true`, so the gate blocks no run that it let through before.
- **Recording script.** `evidence/record-claude.sh` was run here only against a fake `claude`, which costs nothing:
  - Without `--yes`, it refuses (exit 2).
  - With `--yes`, it made three calls. The prompt never appeared in argv. The home path, an email and a key-shaped string were redacted in the saved JSON, and the summary listed every check.
  - It has not been run against the real Claude Code. That is the owner's step (Q6-1), and AOO-06-04 stays open until the owner sends the files back.

## Rebuild of headless and admin (approved by the owner)

`slim/build.sh native` (14 min, exit 0, `ax 2026.3.0 (headless)`) and `cargo build --locked --release -p ax-admin` (exit 0, `ax-admin 2026.3.0`) both built on Linux x86_64. The build started on 06-A, and 06-B files changed while it ran, so it shows only that the tree compiles; it is not a binary of one commit. Installing on the owner's Mac cannot be done from this container (no machine attached). The build output (`target-slim`, `slim/dist`) was deleted afterwards. The next rebuild runs at the end of phase 06, on one commit.

## Deviations

| # | Spec says | Done | Why |
|---|---|---|---|
| D6-1 | V2: detection uses `resolve_cli_path`, and `find_on_path` is removed. | For the other CLIs, detection goes through `ax_installer::cli_catalog::resolve_cli_spawn`. A vendor with an adapter (Claude Code) is the exception: it is looked up on PATH, as its runs start it (`run_program`, which replaces `find_on_path`). | The first live run reported the npm install `…/@anthropic-ai/claude-code/cli.js` at `2.1.42`, because the catalog tries `npm root -g` first. But a run starts the bare `claude` from the inherited PATH, which was `2.1.335`. The admin would have shown a version that runs do not use. |
| D6-2 | Scenario 3: a fake `codex` is listed "with its version". | Codex is listed with its executable and no version, and a note says the catalog has no documented version command. The failing-version case uses Kiro. | No official page shows a Codex version command, and V2 says `version_args` is filled only after the CLI's documentation is checked. |
| D6-3 | — | On Windows, the run program is looked up as `claude.exe` only. | Rust's `Command` appends `.exe` to a bare name and does not try PATHEXT, so a `.cmd` shim is not what a run starts. This is not tested on Windows. |
| D6-4 | Q6-2 names the six cells. | Claude's vendor-level `configuration` and `locationVerified` were lowered too. | Both rested on the same free-text observation. The schema test now refuses a vendor-level `supported`/`partial` that no cell backs. |
| D6-5 | V4: "with `--max-turns 1`". | The tool call of the recording script uses `--max-turns 2`. | One turn to try the Bash tool and one to answer; with 1 turn the denial could not be told from running out of turns. The other two calls use 1. |

## Open

- AOO-06-04 waits for the owner's recorded Claude Code run (Q6-1).
- The Windows lookup (D6-3) is not tested on Windows.
