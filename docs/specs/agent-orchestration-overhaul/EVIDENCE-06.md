# EVIDENCE-06: vendor runtime integration

Spec: [SPEC-06.md](SPEC-06.md) · Plan: [PLAN-06.md](PLAN-06.md)

Status: **built and reviewed; not production-ready.** Slices 06-A to 06-E are built. The review loop ended after 6 independent rounds (5, 2, 4, 3, 1, 0 findings). Ticked in PLAN-06: AOO-06-01, 03, 06, 07, 08. Open for the owner: 02 (deviations D6-1, D6-2), 04 and 05 (both wait for the recorded Claude Code run), the Windows paths, and the `disallowedTools` writer mismatch. Last local gate: 1986 tests pass with 1 known root-only failure (`a_policy_file_that_cannot_be_removed_is_named`), clippy `-D warnings` clean on ax-orchestrator, `cargo fmt --check` clean, slim build ok.

## Slices

| Slice | Commit | RED | GREEN | Suites |
|---|---|---|---|---|
| 06-A one trait, twelve operations | `8d9fd771` | The new tests did not compile (no `OPERATIONS`, no `VendorAdapter::execute`). Mutant: the `usage` default returns `Ok` → `the_adapter_has_twelve_operations_and_a_bare_one_supports_none` fails. | Both scenario 1 and 2 tests pass. | ax-orchestrator + ax-mcp: 780 passed, 0 failed. The `--doc` target failed once in that run while a release build ran next to it; the stderr was not kept. Rerun alone: 0 doctests, ok. |
| 06-B catalog detection | `6ac5b9c2` | The test was written after the first version of the code, so RED was shown in three ways: two mutants (matrix vendors left out → panic at `find`; a failing version command not marked `unknown` → assertion at the `kiro` check), and a real defect found by a live run (below), which the extended test reproduced RED before the fix. | `detection_lists_the_catalog_with_versions_and_names_what_it_lacks` passes. | ax-orchestrator, ax-mcp, ax-utils, ax-usage, ax-policy, ax-installer: 1976 passed, 1 failed (the known `a_policy_file_that_cannot_be_removed_is_named`: the container runs as root). Clippy `-D warnings` clean on ax-orchestrator and ax-installer. Slim build ok. |
| 06-C matrix schema, claimed tools, recording script | `683b3b12` | `tests/vendor_claims.rs` did not compile (no `check_matrix`, `CLAIMED`, `claims`). Mutants: the matrix of `6ac5b9c2` (free-text sources) → all 4 tests fail; the snapshot without `enforcement` → the run test fails. | 4 tests pass: scenarios 4, 5 and 9. | ax-orchestrator, ax-mcp, ax-utils, ax-usage, ax-policy, ax-installer: 1979 passed, 2 failed — the known root-only `a_policy_file_that_cannot_be_removed_is_named`, and `the_manifest_is_sealed_and_pruned_with_the_snapshot`, which pins the snapshot keys and now lists `enforcement` (rerun: 4 passed), so 1980 passed and 1 known failure. Clippy `-D warnings` clean on ax-orchestrator. Slim build ok. |
| 06-D output normalization, schema step 6 | `f969d19f` | `tests/normalize.rs` did not compile (no `cost_usd`/`turns` on `NormalizedOutput`, no `turns`/`vendor_session` on `Run`); `s7_step_six_adds_turns_and_the_vendor_session` failed (no such columns). Mutants: the stored output ignores the result → the result-text run test fails; step 6 without its repair → `s7` fails. | 3 normalize tests and `s7` pass. | First full run: 1983 passed, 2 failed. The known root-only `a_policy_file_that_cannot_be_removed_is_named`, and the 06-A test `claude_code_and_the_shell_runtime_are_one_trait`, whose cost-only JSON `{"total_cost_usd": 0.25}` my first parser refused for lacking `type: "result"` (fixed: `type` is not required, so a cost read before is still read). Clippy flagged a constant assertion in `s7` (removed). Final run on the committed tree: 1984 passed, 1 failed (the known one). Clippy `-D warnings` clean on ax-orchestrator. Slim build ok. |
| 06-E export report, templates, docs | see git log | Scenario 7 (`tests/export_report.rs`, a real registry with a parent, overrides for two vendors and a list mode): failed with `context is neither held nor reported`. Scenario 8 (`ax-mcp/tests/template_install.rs`, with the policy writer): failed with vendor `None` where `claude` was set as the default runtime. | Both pass. The 06-A unit test of the report now also expects `name` (its display name "A" is not its id "a"). | ax-orchestrator, ax-mcp, ax-utils, ax-usage, ax-policy, ax-installer: 1986 passed, 1 failed (the known root-only `a_policy_file_that_cannot_be_removed_is_named`). Clippy `-D warnings` clean on ax-orchestrator (ax-mcp clippy is still blocked by the `ax-neural` error outside this work). Slim build ok. |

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
  - With `--yes`, it made three calls (four since review round 2, D6-6). The prompt never appeared in argv. The home path, an email and a key-shaped string were redacted in the saved JSON, and the summary listed every check.
  - It has not been run against the real Claude Code. That is the owner's step (Q6-1), and AOO-06-04 stays open until the owner sends the files back.

## 06-D: what was checked

- **The JSON shape, from Claude Code's documentation** (read 2026-12-03):
  - https://code.claude.com/docs/en/headless: the CLI's JSON has the answer in `result` and the session in `session_id`. A run that fails prints the failure as the result on stdout and exits non-zero.
  - https://code.claude.com/docs/en/agent-sdk/typescript: the result message `SDKResultMessage` has `type: "result"`, `subtype`, `is_error`, `num_turns`, `result`, `session_id` and `total_cost_usd`. Its error arm (`error_max_turns`, `error_during_execution`, `error_max_budget_usd`, …) has no `result` and carries `errors` instead.
  - https://code.claude.com/docs/en/agent-sdk/cost-tracking: `total_cost_usd` is "a client-side estimate, not authoritative billing data". It is still stored as `reported` (Q6-3: `orch_runs` is the ledger, and its `cost_kind` says who gave the number).
  - That the CLI prints exactly the SDK's shape is not shown by any page. The fixtures `tests/fixtures/claude/{success,max-turns}.json` follow it, use made-up values, and say so in their README. The recorded run (V4) replaces them.
- **Behaviour:**
  - The stored output is the `result` text. Without a `result` (the error arm), or when stdout is not JSON or is JSON of another shape, the output is the stdout, as before.
  - `cost_usd`, `turns` and `vendor_session` are stored when present; `None` means unknown.
  - The raw stdout is in the logs.
  - The run's state still comes from the exit code; `is_error` is not used, and the docs say not to rely on it alone.
  - `ax run show` prints turns and the vendor session when known; `--json` and the remote run views gain `turns` and `vendorSession`.
- **Schema step 6** adds the two nullable columns through the existing repair. An old run keeps them `NULL`.

## 06-E: what was checked

- **Scenario 7.** The test lists every property an agent definition can have (the definition serializes back to all 23 keys of the test agent) and checks each one: either the Claude Code file holds it (`id`, `description`, `instructions`, `vendor`, `model`), or the report names it, with `memory` named `memorySelectors` and reason `not representable`, and `tools` named `tools.deny`. Nothing is reported that is not a property. Only the codex override is reported; the claude override is merged in (`model: d` is in the file). An agent with nothing extra reports nothing.
- **How the report knows.** `ResolvedAgent` gained two fields, `overrideVendors` and `listModes`, serialized only when set, so run snapshots of agents without them are unchanged. The report reads `parent` from the merged layers.
- **Scenario 8.** Through the real policy writer, `templates::install` writes `.agents/agents/code-reviewer.md` with `enabled: false`, `vendor: claude` when the machine's `orchestration.defaultRuntime` is `claude`, and no `permissions`, `grants` or `budget`. Without the default, the file has no `vendor`. `--global` still creates a global agent, which is not a policy file; the guide says so.
- **Found, not changed:** policy export (`ax agent sync`) writes `disallowedTools` into `.claude/agents/<id>.md`, while the adapter's `ax agent export --vendor claude` reports `tools.deny` as dropped. The two writers of a Claude Code file differ. Neither is verified against Claude Code (V4), so neither was changed. The guide states the difference, and it is listed under Open.

## Rebuild of headless and admin (approved by the owner)

`slim/build.sh native` (14 min, exit 0, `ax 2026.3.0 (headless)`) and `cargo build --locked --release -p ax-admin` (exit 0, `ax-admin 2026.3.0`) both built on Linux x86_64. The build started on 06-A, and 06-B files changed while it ran, so it shows only that the tree compiles; it is not a binary of one commit. Installing on the owner's Mac cannot be done from this container (no machine attached). The build output (`target-slim`, `slim/dist`) was deleted afterwards. The next rebuild runs at the end of phase 06, on one commit.

End of phase 06, on one commit (`440e6275`, clean tree): `slim/build.sh native` exit 0 in 583 s (`ax 2026.3.0 (headless)`, `slim/dist/ax-linux-x86_64`), and `CARGO_TARGET_DIR=target-slim cargo build --locked --release -p ax-admin` exit 0 in 154 s (`ax-admin 2026.3.0`), on Linux x86_64. Installing on the owner's Mac cannot be done from this container. `target-slim` and `slim/dist` were deleted afterwards.

## Review rounds

| Round | Reviewer | Findings | Fixed |
|---|---|---|---|
| 1 | independent read-only subagent, slices 06-A to 06-E | 5 | 5 |
| 2 | independent read-only subagent, the whole phase 06 diff and the round-1 fixes | 2 (1 major, 1 minor) | 2 |
| 3 | independent read-only subagent, the round-2 fixes | 4 (1 major, 3 minor) | 4 |
| 4 | independent read-only subagent, the round-3 fixes | 3 (minor) | 3 |
| 5 | independent read-only subagent, the round-4 fixes and every path that starts a version command | 1 (minor: two comments named only the round-3 callers) | 1 |
| 6 | independent read-only subagent, the round-5 fix and a full pass of the phase against SPEC-06, PLAN-06, the guide and README | **0** | — |

Round 1 fixes:
1. **A version command could hang detection.** `run_version` waited for the pipes to close, so a CLI that left a child holding stdout blocked it, and the 10 s limit stopped only the direct child. The command now runs in its own process group. After the deadline, or when the pipes stay open more than 0.5 s after exit, the whole group is killed with `kill(2)` (`ax_utils::group::kill_group`, not a `kill` program on PATH). `tests/detect.rs` adds two cases: a CLI that prints its version and leaves a background child (answered in under 3 s; the child never writes its marker) and one that hangs (answered in under 15 s, version "unknown", error "did not finish").
2. **The recording script's tool check could be fooled.** The probe string was in the prompt, so a model quoting it looked like Bash ran. Also Bash was not in `--allowedTools`, so `--disallowedTools` was not tested against an allow. The probe value is now random and only in the environment variable `AX_PROBE_VALUE`. The call passes `--allowedTools "Read,Bash" --disallowedTools Bash`, the comma form the adapter writes, and the summary gives one verdict: ran, denied or inconclusive. Checked with four fake `claude` programs: one that quotes the prompt (inconclusive), one that echoes the variable (ran), one that records a denial (denied), and one that prints an array (see 3).
3. **The recording script stopped on JSON that is not an object.** It now writes `NOT A JSON OBJECT (<type>)` and goes on with the next call.
4. **`cargo fmt --check` failed** on six phase-06 files. `cargo fmt --all` changed only those files.
5. **An export dropped another vendor silently.** An agent whose vendor is `codex`, exported to Claude Code, now reports `vendor` with the reason naming `codex`. `tests/export_report.rs` checks it (RED before the fix).

Round 2 fixes:
1. **Major: the recording script's "denied" verdict claimed more than it saw.** A denial does not say why; if Claude Code does not read the comma form `Read,Bash` as two tools, Bash is denied by the allow list alone and "`--disallowedTools` won" would be false. A control call now allows Bash with `--allowedTools "Read,Bash"` only. "Denied" is given only when that control ran Bash; otherwise the verdict is `INCONCLUSIVE` and names the allow list. Checked with five fake `claude` programs: deny wins (allow ran, tools denied), the allow list broken (allow DENIED, tools INCONCLUSIVE), the deny ignored (tools RAN), prompt quoting (both INCONCLUSIVE) and an array (NOT A JSON OBJECT). The script now makes four calls (D6-6).
2. **Minor: Ctrl-C left a hung version command running.** Its own process group is out of reach of the terminal's SIGINT. `vendor::stop_version_checks()` kills every version command still running, with what it started; `run_version` registers each one for as long as it runs. `ax vendor detect` runs detection off the async thread and, on Ctrl-C or SIGTERM, calls it and exits with an error naming how many were stopped. The server calls it when it shuts down (moved to the right server in round 3). The remote `vendors` action now runs detection on a blocking thread instead of an async worker. `tests/detect.rs` stops a hanging check that started a child: the check returns in under 3 s, the child never writes its marker, and the registry is empty afterwards. With `stop_version_checks` killing nothing (mutant), the test fails ("took 9.0s"). End to end, with the slim debug build on Linux: `ax vendor detect` with a fake `kiro-cli` that hangs and starts a child, SIGINT to ax after 2 s. ax exited 1 with `interrupted; 1 version command(s) still running were stopped` (now worded `were killed`), no `sleep` of the fake was left, and its child never wrote its marker.

Round 3 fixes:
1. **Major: the shutdown hook was in the wrong server.** It was added to `ax server` (`server_http.rs`), which never runs a `vendors` action. It is now in `ax mcp remote serve` (`crates/ax-mcp/src/remote/server.rs`), the server that does, and removed from `ax server`. Not covered by an automated test: the hook is one call in the shutdown future, after the signal.
2. **Minor: the stop was a one-time kill, not a cancel.** `detect_all` went on and could start the next version command (Kiro after Claude) after the kill, and that one could outlive ax. The stop now also sets a flag for the rest of the process: `run_version` refuses to start a command, and a command started just before is refused when it registers (the check and the insert share the lock with the stop) and is killed. `tests/detect.rs` checks that a version command asked for after the stop is not started (its marker is never written) and reports `unknown` with "stopped". RED before the fix (the version was read). Each guard alone passes this test, because a refused registration kills the command before it acts; with both removed it fails.
3. **Minor: Windows.** `ax vendor detect` does catch Ctrl-C on Windows, and the count claimed kills that never happened. `stop_version_checks` now returns 0 outside Unix, the CLI then says `interrupted; no version command was killed`, and the guide says what Windows does. Not tested on Windows.
4. **Minor: the new code was inserted between `run_version` and its doc comment.** The comment is back on `run_version`, and the registry has its own.

Round 4 fixes:
1. **`ax worker status` and `ax worker list` left a hung version command running after Ctrl-C.** They run `claude --version` too, without the handling `ax vendor detect` got. Both commands now go through one wrapper in `orch.rs` (`interruptible`), and the adapters' detection is one function, `vendor::detect_runtimes`, shared with the remote `workers` action. End to end with the slim debug build, a fake `claude` whose `--version` hangs and starts a child, SIGINT after 2 s: `ax worker status` and `ax vendor detect` each exit 1 with `interrupted; 1 version command(s) still running were killed`, nothing of the fake is left, and its child never writes its marker. With `worker status` calling detection without the wrapper (mutant, rebuilt): ax exits 130, the fake is left running, and its child writes the marker.
2. **A command refused at registration could outlive ax.** ax exited at once after the stop, before the detection thread reached the refusal. The wrapper now waits up to 3 s for the detection thread after the stop (it ends quickly: later commands are refused, killed ones end), and says so if it did not end. This race (a spawn between the signal and the registration) is not reproduced by a test.
3. **The remote `workers` action ran version commands on an async worker.** It now runs `detect_runtimes` on a blocking thread, as `vendors` does.

Round 5 fix: the comments on `stop_version_checks` and on the shutdown hook of `ax mcp remote serve` now name every caller (`ax worker status`/`list`, the `workers` action). Comments only; nothing else changed.

## Deviations

| # | Spec says | Done | Why |
|---|---|---|---|
| D6-1 | V2: detection uses `resolve_cli_path`, and `find_on_path` is removed. | For the other CLIs, detection goes through `ax_installer::cli_catalog::resolve_cli_spawn`. A vendor with an adapter (Claude Code) is the exception: it is looked up on PATH, as its runs start it (`run_program`, which replaces `find_on_path`). | The first live run reported the npm install `…/@anthropic-ai/claude-code/cli.js` at `2.1.42`, because the catalog tries `npm root -g` first. But a run starts the bare `claude` from the inherited PATH, which was `2.1.335`. The admin would have shown a version that runs do not use. |
| D6-2 | Scenario 3: a fake `codex` is listed "with its version". | Codex is listed with its executable and no version, and a note says the catalog has no documented version command. The failing-version case uses Kiro. | No official page shows a Codex version command, and V2 says `version_args` is filled only after the CLI's documentation is checked. |
| D6-3 | — | On Windows, the run program is looked up as `claude.exe` only. | Rust's `Command` appends `.exe` to a bare name and does not try PATHEXT, so a `.cmd` shim is not what a run starts. This is not tested on Windows. |
| D6-4 | Q6-2 names the six cells. | Claude's vendor-level `configuration` and `locationVerified` were lowered too. | Both rested on the same free-text observation. The schema test now refuses a vendor-level `supported`/`partial` that no cell backs. |
| D6-5 | V4: "with `--max-turns 1`". | The tool call of the recording script uses `--max-turns 2`. | One turn to try the Bash tool and one to answer; with 1 turn the denial could not be told from running out of turns. The other two calls use 1. |
| D6-6 | V4: "runs Claude Code once with each flag"; Q6-1: "one call". | The script makes four calls: base, an allow-only control, allow plus deny, and model. | Without the control, a Bash denial could not be told apart from an allow list that does not name Bash (review round 2). |

## Open

- The two writers of a Claude Code agent file differ on `disallowedTools` (06-E above). Which one is right waits for the recorded run.

- AOO-06-04 waits for the owner's recorded Claude Code run (Q6-1).
- The Windows lookup (D6-3) is not tested on Windows. On Windows a version command is not in a process group, so a hang kills only the command itself; detection still returns, after at most 10 s plus 1 s for the pipes. Not tested on Windows.
