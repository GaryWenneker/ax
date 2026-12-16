# Audit: merge of main f0748efa and corrective round P15-C01b

Scope:
- **(a)** The merge of `origin/main` at `f0748efae` into `claude/new-session-ei5m3p`. The merge commit is `0d06e500a` (parents `afbefe169` branch, `f0748efae` main; merge base `1fe9146fb`), recorded in `fe8216650` (`execution/rounds/MERGE-main-f0748efa.md`). Also the later clean merge `8cda5bc07` (main `3cfb0c374`, including the wasmtime bump `f05bb7802`).
- **(b)** Corrective round P15-C01b, `d096217d7` (`execution/rounds/P15-C01b.json`).

Audited tree: `claude/new-session-ei5m3p` at `8cda5bc07`.

Background read first:
- `PROGRESS.md`: P12 routing, P13 admin, P14 replication and purge.
- `OWNER-DECISIONS.md`: OD-26 and OD-33 to OD-39.

Method:
- I read the code with read, grep and git, plus `diff`, `comm`, `sort` and `awk` over `git show` output.
- Nothing was built, compiled, run or tested (OD-33). No cargo or npm, and no repository script.
- Python was used once, for one purpose only: re-deriving the FNV-1a legacy fingerprints from `git show f0748efae:<path>`, read-only (task item 5).
- ax: MCP and CLI are unavailable (Mode: DEGRADED). I wrote no offline events.

Every finding is marked VERIFIED (traced in code with file:line) or SUSPECTED.

## Verdict

**FAIL.** There is one P2 finding (MRG-F01): a compile error in the `ax-mcp` library tests, caused by the merge. It blocks the test step of the combined OD-33 build. The fix is two arguments.

Findings by severity:

| Severity | Count |
|---|---|
| P0 | 0 |
| P1 | 0 |
| P2 | 1 |
| P3 | 1 |
| P4 | 2 |
| P5 | 1 |

Four of the five are VERIFIED and one (MRG-F04) is SUSPECTED.

No branch feature and no main feature was found lost. Neither merge made a write reachable by a reader, or an admin-only action reachable by a project user. MRG-F02 is a main behaviour that the merge carried over as it was. The machine-wide switches stay CLI-only on the server (OD-36). `Cargo.lock` is consistent. The C01b fixes are correct, and the three fingerprints I re-derived match.

## Findings

### MRG-F01 (P2, VERIFIED): `validated_call_args` test calls have the wrong arity

- **Where:** `crates/ax-mcp/src/remote/server.rs:6154` and `:6160`, in the test `an_answer_with_real_history_and_earlier_turns_passes_the_chat_id_check`.
- **Statement:**
  - The branch changed `validated_call_args(id, project, args)` to `validated_call_args(id, project, tool, args)` (`:3923-3928`). The chat-id keys now depend on the tool's schema (`chat_id_keys(tool)`, `:3907`).
  - Main added this test in `508d1e36f`, with three arguments.
  - The file did not conflict at that spot, so the merge kept the three-argument calls. The production call site (`:3274`) passes `&name`.
- **Scenario:** `cargo test -p ax-mcp` (and clippy `--all-targets`) fails with E0061 (this function takes 4 arguments but 3 were supplied). The whole lib test target of `ax-mcp` does not compile, so none of its tests run in the combined build.
- **Fix:** pass the tool the arguments belong to, `"ax_answer"`:
  - `validated_call_args(&Some(json!(1)), &project(), "ax_answer", args)`
  - and the same for `old`.
- **Why the assertion still holds:**
  - The `ax_answer` schema has no `conversation` property (`crates/ax-mcp/src/answer_tool.rs:213-230`). So `conversation` stays a chat key, and the array in `old` is still refused as an invalid chat id.
  - `earlierTurns` and `history` are not chat keys.

### MRG-F02 (P3, VERIFIED): any remote read grant can switch this machine's answer backend and run a vendor CLI

- **Where:**
  - `crates/ax-capability/src/lib.rs:522-535`: `ax_answer` is `RemoteTier::Context`.
  - `crates/ax-mcp/src/remote/server.rs:919-952`: `tool_permitted` passes `is_remote_context`.
  - `crates/ax-mcp/src/remote/server.rs:2424`: the client scope.
  - `crates/ax-mcp/src/answer_backends.rs:64-70`: `backend` changes this machine's choice, and `test` runs a vendor CLI.
- **Statement:**
  - Main lists `ax_answer` in `CONTEXT_TOOLS`. The merge encoded that faithfully as the Context tier.
  - A client token needs `admin:nodes` for `backend` and `test`.
  - A project credential that is not a client token, with only the read grant, passes `tool_permitted` for every action. That includes `action=backend`, which writes a machine-wide setting for every project on the host, and `action=test`, which starts a vendor CLI process on the server.
  - Main behaves the same way, so this is not a merge regression. But it is now part of the branch's reviewed registry. It runs against the principle of OD-36: machine-wide state is changed only from the CLI on the server.
- **Scenario:** a read-only API key for project A calls `ax_answer {"action":"backend","backend":"codex"}` over remote MCP or REST. Every project on the server now answers through that CLI.
- **Fix:** an owner decision. Make `backend` and `test` admin-grant only remotely, as `ax_neural_model` writes are (`tool_permitted`: `!answer_backends::writes(args)` for a non-admin), or refuse them remotely as `ax_delivery replay` is (`server.rs:3157-3163`). Then add a `tool_permitted` test.

### MRG-F03 (P4, VERIFIED): the model-wait skill is now an ax-owned stamped file that `ax uninit` leaves behind

- **Where:**
  - `crates/ax-installer/src/cli_only.rs:753-767`: C01b writes `.agents/skills/ax-model-wait/SKILL.md` through the managed, stamped writer.
  - `CLI_ONLY_FILES` (`:67-79`), `CLI_SURFACES` (`:1115-1128`) and `cli_surface()` (`:1057`) do not name the file.
- **Statement:**
  - C01b's fix of the `write_file` arity is correct: six arguments, the legacy list, and `force`.
  - It makes the skill a stamped ax file. Yet `remove_cli_surfaces` (`ax uninit`) and `verify_cli_only` do not know it.
  - On main the file was also never removed. The gap is not new, but the branch's uninit contract (P05) is that every stamped ax file is removed while unmodified.
- **Scenario:** after `ax install --mode cli-only` and then `ax uninit`, an unmodified, stamped `.agents/skills/ax-model-wait/SKILL.md` stays in the project.
- **Fix:** add the path to `CLI_SURFACES`, with `cli_surface()` mapping it to `file(MODEL_WAIT_SKILL, legacy::CLI_MODEL_WAIT_SKILL)`. Decide whether `CLI_ONLY_FILES` should include it. It does not teach the memory procedure, so `verify_cli_only` and `installed_cli_only_files_carry_the_offline_procedure` would need an exception.

### MRG-F04 (P4, SUSPECTED): `catalog_payload_size` ceiling set without a measurement

- **Where:** `crates/ax-mcp/tests/catalog_payload_size.rs:93`, `MAX_CHARS = 25_000`.
- **Statement:** the merge raised the ceiling from 24 500 to 25 000 by estimate. The merged default catalog carries both sides' schema additions: the branch's `externalChatId` and `status`, and main's `ctx`, `used`, `modelJob`, `choice`, `modelWaitMs`, the project-intelligence tools and more.
- **Scenario:** the test fails in the combined build, or passes with a ceiling far above the real size, which weakens the guard.
- **Fix:** measure the catalog in the combined build, and set the ceiling to the measured size plus a small margin (already listed in both round records).

### MRG-F05 (P5, VERIFIED): stale comment on the stop-training guard

- **Where:** `crates/ax-mcp/src/server.rs:131-137`.
- **Statement:** the comment says the guard covers "a failed write to stdout returned with `?`" and "stdin closed". That stays true under main's new loop (`route_engine_reply(...)?`, `send_outs(...)?`, and `return Ok(())` on EOF or channel disconnect, `:155-197`).
  - It does not mention that stdin is now read on the `ax-stdin` thread.
  - A disconnected channel (the thread ended after a read error it already forwarded) also returns through the guard.
  - The behaviour is correct; only the wording is incomplete.
- **Fix:** optional. Mention the reader thread in the comment.

## 1. Feature loss across the 48 conflicted files

**Method.** `git merge-tree --write-tree 0d06e500a^1 0d06e500a^2` reproduces the 48 conflicted files. For each file (except `Cargo.lock`, see section 4), I computed two sets of lines, trimmed and order-independent:
- lines a side added against the merge base that are absent from the merge result;
- for both sides.

Then I read every remaining line in context.

**Result.** No feature is lost. Every line that is missing from the result is one of these:
- **Combined.** The PageId unions in `pages.ts`, `NO_SETTINGS` in `settings.tsx`, the union lists in `pages.test.ts`, the `package.json` test script (no duplicates, every listed test file exists), the feature lists in `slim/*`, the release and CI workflows and `mcp-server.md`, the `seedVersion` 12, and the remember `action` enum with `status`.
- **Replaced by an equivalent.**
  - main's literal `CONTEXT_TOOLS` / `ADMIN_TOOLS` became registry tiers.
  - main's `settings_tool_as(...)` became `settings_from(..., origin)` inside main's audit wrapper (`settings_tool.rs:185-258`).
  - main's seeded paragraphs became the `capture_text!`, `topic_notes_text!` and `answer_model_text!` macros (`ide_seed.rs:46-63`, used at `:299-363`).
  - main's server-instructions paragraphs became literals (`tools.rs:9744-9771`).
  - `check_credentials` gained main's third argument (`validate.rs`).
  - main's race-replay fix in `ax-memory/src/offline.rs` is covered by the branch's transactional `remember_operation`: `if !inserted` returns the existing row as a replay (`offline.rs:1372-1383`).
- **Updated test counts and comments:** settings 47 or 35 became 54, and the payload ceiling.

Branch features checked in the merged tree:
- **P12 routing.**
  - Preflight: `route_prompt_memories`, then main's `model_added` (`tools.rs:2448-2476`).
  - Recall: routing only for free text at hot depth with `memoryProviders.enabled`, otherwise `recall_explicit` (`tools.rs:4917-4945`, `route_recall(Some(&router), ...)` matches `ax-memory/src/provider/route.rs:426`).
  - The `providers` reply field (`:5035`) and `recall_metadata` (see section 5).
- **P13.**
  - Settings rows: the learned group, `Origin` and `in_run` (`settings_tool.rs:362-380`).
  - The OD-36 refusal on remote MCP (`server.rs:3194-3204`) and REST (`tools_rest.rs:1447`).
  - `ax_admin` view with its admin gate and its denied audit row (`server.rs:2737-2769`), and `AdminGrant` for clients (`:2460`).
  - The seeding repair: schema `:393`, dispatch `tools.rs:7023, 9067`, and `seeding_writes` counts `repair` and `remove_internal` (`server.rs:2302-2310`).
- **P14.**
  - The learned-memory admin-only actions `affected` and `sweep`: `LEARNED_MEMORY_READ_ACTIONS` excludes them (`tools.rs:9835-9856`), `tool_permitted` arm `server.rs:947`, and the client scope `:2439`.
  - Replica refusal by status (`server_replica.rs:359`, unchanged by main).
  - Reply-cache clearing on purge, both in `ax_remember purge` (`tools.rs:4744-4757`) and in `ax_memory_manage forget` (after main's `forget_use`, `:7913-7932`), and on the CLI (`ax-cli/src/commands/memory.rs:106-110, 937`).
- **Remote tiers and the audit log.** `audited_admin_write`, `audit_denied_admin_write` and `admin_audit` are unchanged (`server.rs:2317-2360`).
- **Stop training on exit.** `StopTrainingOnExit` lives for all of `run_stdio_server`. It is declared before main's stdin thread and loop (`server.rs:137`), and the ppid watchdog also stops training (`:115-118`).
- **`ax admin log|governance`.** These are reachable with and without the `admin` feature (`main.rs:3511-3526`). Without the feature, a bare `ax admin` gives a clear error (`:3897-3902`). `is_admin` and `names_admin` exclude `log` and `governance` (`:4786-4810`).

Main features checked:
- **ax-mcp:**
  - `tools.rs`: `countText`, `recall_explicit`, `fuse_recall`, origins, titles, `checkpoint_turn`, `remember_inner` / `note_decision`, `forget_use`, and the Answer model and Project intelligence paragraphs.
  - `remote/server.rs`: the `/projects/{project}/events` route (`:391`), the `ax_project_memory` / `ax_artifact` / `ax_intel` arms (`:936-941`), `policy_scope_grant` and `policy_grant` on both call paths (`:3345-3358`, `:3420-3428`), `rewrite_tool_list` offering the three project-intelligence tools and `ax_answer` (`:4037-4050`), and the `ax_delivery replay` refusal (`:3156-3162`).
  - `server.rs`: the stdin thread, the elicitation front, `route_engine_reply`, `send_outs` and `send_value`, and the call-record fields.
  - `settings_tool.rs`: the neural and source sections.
  - `tool_filter.rs`: main's three new tools in the snapshots.
  - `tool_schemas.rs`: the preflight `ctx`, `used`, `modelJob`, `choice` and `modelWaitMs`.
- **ax-cli:**
  - `main.rs`: every one of the 124 `Commands` variants is dispatched. `Install` has `no_statusline` and `shared_policy`. The admin interface options are rebuilt into `ax_admin::cli::Options` (`:3876-3896`).
  - `commands/mod.rs`: modules from both sides.
  - `doctor.rs`: `run(mode, path, json, fix)` and the call at `main.rs:3732`.
  - `upgrade.rs`: `refresh_agent_hooks()` runs before the seed (`:137`).
- **ax-admin web-ui:** main's pages (memory history, notes, intel, artifacts, preflight quality, environments) and the overview PillarCard.

`8cda5bc07` (clean merge) was checked for the same kind of break:
- `RememberArgs` gains `path`. Its one literal (`main.rs:3269-3283`) names it.
- `History` gains `project` and `dry_run`. They are destructured at `main.rs:3354-3378`, and `run_history_assign` and `run_history_unassigned` exist (`memory.rs:365, 386`).
- The `ax_session kind` description and the history `assign dryRun` are main-only.

## 2. Security after the merge

- **Remote permission arms for main's new tools:**
  - `ax_project_memory`, `ax_artifact`, `ax_intel`: reads need any grant; writes need the write grant (`tool_permitted` `:936-941`). The client scope is `memory:read` or `memory:write` per action (`:2429-2432`). The refusal message names them (`:3215-3231`). This matches main.
  - `ax_neural_model`: admin tier (`lib.rs:675-685`). The client pre-check is `admin:nodes` for writes (`:2441`).
  - `ax_delivery`: admin tier. `replay` is refused (`:3157`).
  - The six neural read tools: admin tier, with `ActionWrites::Never`.
  - `ax_global_policy`: `RemoteOnly(global_policy_actor)`, with the client pre-check deferred to its own gate (`:2398`, `:2791-2811`).
  - Each of these equals main's lists, and none is reachable by a lower grant than on main. MRG-F02 is the one main behaviour worth an owner decision.
- **The branch's admin-only actions:**
  - The `ax_learned_memory` admin actions and `ax_admin` stay admin-grant only.
  - `ax_intelligence` and `ax_admin` have `AdminGrant` client pre-checks (`:2458-2460`).
  - `admin_tool_permitted` is unchanged (`:2165`).
- **`policy_grant` with the branch audit log:**
  - `policy_grant` is set only for `ax_policy_manage` (`:3246-3253`). That point is reached only after the admin gate, because `ax_policy_manage` is an admin-tier tool. It is the same placement as main's (`main:2740`).
  - On the mutating path, `policy_grant` is moved into the spawned task beside `submitter` and `uploader`. `Grant` holds only `String` and `Option<String>` fields (`policy_scope_grant.rs:14-19`), so it is `Send + 'static`.
  - `audited_admin_write` is unchanged: settings set, seeding writes and the learned admin writes (OD-35 answer 4). The policy wide grant keeps main's own audit trail.
- **Main's events route** (`:2470-2514`): `authorize` with the branch's three-tuple signature (`:754-765`). It sends topic names only (`usage`, `history`, `graph`, `memory`, `policy`, `settings`, `global`), with no record content. Client-token scopes are not checked there, as on main.
- **Registry remote tiers:** no tool moved to a lower tier than main gives it. The neural read tools moved from `NotRemote` (branch) to Admin (main's `ADMIN_TOOLS`). `READ_TOOLS` (`:2110-2142`) lists them, so an ax-admin read of them is not recorded, as on main.
- **OD-36:** `remote_machine_wide_refusal` is still called on both remote transports. `settings_tool_as` uses `call_origin()`, so a remote caller is never `Origin::Cli`. The local stdio MCP server is refused by origin as before. The CLI `ax settings` passes `Origin::Cli` (`settings_cmd.rs:15, 44`).

## 3. Semantic breaks in files that merged without conflict

**Method:**
1. I extracted every non-test function signature (`fn name(...)` up to `{` or `;`) from the base, the branch and main.
2. For each (file, name) that is unique per file, I listed the signatures a side changed: 35 on the branch and 18 on main.
3. For each, I grepped the other side's added lines for calls, and the merged tree for every call site.
4. I did the same for struct field sets (23 branch-changed, 33 main-changed; cross-side literals) and for enum variant sets.

Results:

| Changed on | Function | Other-side call sites in the merge | Status |
|---|---|---|---|
| branch | `validated_call_args(+tool)` | `remote/server.rs:6154, 6160` (main test) | **break, MRG-F01** |
| branch | `write_file` (cli_only, +3 args) | `cli_only.rs:756` | fixed by C01b |
| branch | `uninit::run(+keep_instructions)`, `uninstall::run(+keep_instructions)` | `main.rs:3203, 3229` | ok |
| branch | `server_data::download -> ReplicationError` | `server_replica.rs:446` | ok |
| branch | `refused -> ReplicationError` | `server_replica.rs`, `server_data.rs` (main did not touch them) | ok |
| main | `check_credentials(+ids_are_identifiers)` | `validate.rs` `find_event_credential` | ok (resolved in the merge) |
| main | `begin_cli_turn(+explicit)` | `preflight.rs:96`, `tool_cmd.rs:91` (branch-touched files) | ok, five arguments |
| main | `writable_project_item(+wide)` | `tools.rs:7250, 7292, 7338, 12667-12680` | ok |
| main | `remote_policy_manage_allowed(+wide)` | `server.rs:3248` | ok |
| main | `index_context(Option<&GraphStats>)` | `tools.rs:3479` | ok |
| main | `logs_tool(&mut Ax)` | `tools.rs:187` | ok |
| main | `doctor::run(+fix)`, `query::run(+meaning)`, `run_history(range)`, `run_remote_init(Option<PathBuf>)` | `main.rs:3732, 3252, 3431, 4489` | ok |
| main | `export_with`, `push_open`, `recalled_turn_ids`, `turn_history_block`, `state_path` | main-only call sites | ok |

- **Structs:** no struct changed by one side is built as a literal in code the other side added. `RemoteState`, `Principal` and `Services` are built through functions. The only cross-side literal, `MemoryRow` in the new C01b test, names all 12 fields (`types.rs:40-59`).
- **Enums:** only `Commands` changed on both sides. All 124 variants are dispatched, and `cli_command_name` ends in a wildcard.
- **ax-web:** no function the branch changed is called from `crates/ax-web` or `crates/ax-desktop-client`. The one `persist(` hit is `tempfile`'s.

## 4. `Cargo.lock`

- **Members:** all 45 workspace members have exactly one `[[package]]`, with the version from their `Cargo.toml`. The five branch crates are at 2026.13.3 after C01b.
- **Dependency names:** for every member, the lock's dependency names equal the union of `[dependencies]`, `[dev-dependencies]`, `[build-dependencies]`, target tables and `package =` renames in its `Cargo.toml`. That includes optional dependencies. No member differs.
- **References:** all 1 148 distinct dependency references in the lock resolve. A bare name is unique among the 1 153 packages, and every `name version` pair exists. There are no duplicate `[[package]]` entries.
- **Against main's head:** the merged lock differs from main's `3cfb0c374` lock only by additions. These are the five branch packages and the added path dependencies of `ax-cli`, `ax-mcp`, `ax-installer`, `ax-offline`, `ax-policy` and `ax-remote-client`. Main's lines are unchanged.
- **Third-party requirements:** the branch crates' own requirements are met by the single locked versions: axum 0.8.9, sysinfo 0.40.5, tower 0.5.3 (`util`), keyring 3.6.3, zeroize 1.9.1, chrono 0.4.45 (`clock`, `std`), unicode-normalization 0.1.26 and tempfile 3.27.0. reqwest and thiserror are pinned in the lock as 0.12.28 and 1.0.69.
- **Features:** the feature sets are identical to those other members already request. The six other keyring users have the same five features. So no optional dependency of a third-party crate becomes active that the lock lacks.
- **wasmtime:** `crates/ax-plugins/Cargo.toml:20` is `=51.0.1`. All 15 `wasmtime*` packages are at 51.0.1, the `cranelift*` family is at 0.138.1, and no 48.0.9 entry is left. The `0.125` match is inside a checksum.

## 5. P15-C01b

- **`recall_metadata`** (`smart_output.rs:179-209`): the logic is correct. `MemoryMatch` flattens `MemoryRow` (`types.rs:62-70`), so `entry.get("memory")` falls back to the entry. `title`, `createdAt`, `sessionId` and `turnId` fall back to the memory's own fields (`created_at` for the time). The two new tests build a real `MemoryMatch` with all 12 fields, and their assertions follow from the code. The old nested-shape test is kept.
- **Legacy fingerprints**, re-derived with Python from `git show f0748efae:<path>` as `legacy_fingerprint` does it (FNV-1a 64, CRLF to LF):
  - The model-wait skill, whole file with trailing whitespace trimmed: `0x53206b3907bba28b` = `CLI_MODEL_WAIT_SKILL[0]`.
  - `.github/copilot-instructions.md`: `0x78e2336528b5d789` = `CLI_WHOLE_SHARED_FILES` entry.
  - `.clinerules`: `0xc21c5b589cb26dc9` = entry. Main writes these files verbatim (`write_file` at f0748efa, `cli_only.rs:292-308`), so the fingerprint is taken over the right text.
  - The CLAUDE block: rebuilt from main's `concat!`, raw strings and the `memory_procedure!` / `offline_procedure!` macros. It equals the new fixture `main_f0748efa_claude.md` byte for byte (6 124 bytes). Its inner text gives `0x6bfeee1b10d62737` = `LEGACY_BLOCK_FINGERPRINTS` "94b19a13 (main, = f0748efa):CLAUDE".
  - The agents and Cline fixtures give the listed values (`0xd4bab42dd073d87e`, `0x652943ac26359e0e`).
  - The fixtures start and end exactly on the markers, as the test slices them.
- **`INSTRUCTIONS_VERSION` 5** (`managed.rs:94-100`): the doc entry has been added. No test or fixture pins `v=4`.
- **`write_file` fix:** correct (see MRG-F03 for the remaining surface gap).
- **`tool_catalog`:**
  - `ax_learned_memory` and `ax_intelligence` are `action`, and `ax_capabilities` is `internal`.
  - `answer_catalog` leaves out tools with a registry `feature`. Only `ax_intelligence` has a schema in `extra_tools()`; `ax_orchestration` and `ax_replication` are remote-only definitions and were never in the generated file.
  - The hand-regenerated `answerTools.json` contains `ax_capabilities` and `ax_learned_memory`.
  - Its `ax_seeding` `inputSchema` matches the merged schema (`tool_schemas.rs:388-412`).
  - The only other fact-tool schemas that differ from main are action-kind spec tools, whose schemas are not emitted.
- **`cli.md`:** rows for `ax admin log` and `ax admin governance`. `scripts/check-cli-docs.mjs` counts table rows under the `ax admin` section, so these satisfy it.
- **Versions:** the five crates are at 2026.13.3 in `Cargo.toml` and `Cargo.lock`, and every member agrees (section 4).
- **Registry review:** I agree with every classification in `P15-C01b.json` "registry", except that `ax_answer` warrants the owner decision in MRG-F02.

## 6. Untouched areas

- `git diff --stat origin/main HEAD -- crates/ax-web crates/ax-desktop-client` is empty (`origin/main` = `3cfb0c374`).
- **Workflows:** `git diff origin/main HEAD -- .github/workflows` changes only `ci.yml` (+16/-1) and `release.yml` (2 lines). These are feature lists and new manual-run steps. No `on:` trigger line is added or changed: ci.yml stays `workflow_dispatch` only. The triggers of the other workflows are main's own and unchanged.

## 7. Compile-risk table

| # | File:line | Risk | Status |
|---|---|---|---|
| 1 | `crates/ax-mcp/src/remote/server.rs:6154, 6160` | E0061: 3 arguments to the 4-argument `validated_call_args` | **certain** (MRG-F01) |
| 2 | `crates/ax-cli/src/main.rs:1087-1111, 2017-2020` | `Commands::Admin` has `#[cfg(feature = "admin")]` fields, an optional subcommand and a `#[command(flatten)] Interface(ax_admin::cli::Command)` variant in `AdminCommands`. Derive inputs are cfg-stripped, and clap 4 supports a flattened subcommand enum. Check both feature sets. | low |
| 3 | `crates/ax-cli/src/main.rs:3876-3901` | Dispatch arms: with `admin`, the catch-all `Commands::Admin {..}` comes after the log/governance arms. Without it, `{ action: None }` makes the match exhaustive. | low |
| 4 | `crates/ax-mcp/src/remote/server.rs:3341-3358` | `policy_grant` moved into `tokio::spawn`; `Grant` is `Send + 'static` | low |
| 5 | `crates/ax-mcp/src/tools.rs:4924-4945` | `route_recall(Some(&router), ...)` signature matches (`route.rs:426`). It is the same `&Router` across an await as the pre-merge code. | low |
| 6 | `crates/ax-mcp/src/tool_catalog.rs:548` | `ax_remote_client::capability::get(&name).is_some_and(\|c\| c.feature.is_some())`: `feature` is `pub` (`ax-capability/src/lib.rs:201`) | low |
| 7 | `crates/ax-mcp/tests/catalog_payload_size.rs:93` | Ceiling not measured | test risk (MRG-F04) |
| 8 | `crates/ax-admin/web-ui/src/generated/answerTools.json`, `site/src/content/docs/reference/answer-tools.md` | Regenerated by hand; `generated_catalogue_and_docs_are_current` compares them byte for byte | test risk |
| 9 | `crates/ax-policy/src/ide_seed.rs` tests, `crates/ax-policy/tests/fixtures/instructions_reference_outline.txt`, instructions validation | Seeded and generated texts now carry main's paragraphs and tools | test risk |
| 10 | `crates/ax-installer/src/cli_only.rs:1519-1530` | `installed_cli_only_files_carry_the_offline_procedure` iterates `CLI_ONLY_FILES`, which does not name the model-wait skill. It is not affected now, but would be if the file were added without an exception (MRG-F03). | note |
| 11 | `Cargo.lock` | Consistent by name, version and feature set. Checksums and cargo's own resolution are not verified without cargo. | low |
| 12 | `crates/ax-mcp/tests/remote_admin.rs`, `crates/ax-mcp/src/settings_tool.rs` tests | Settings count 54 (25 + 10 + 19), derived by reading | low |
| 13 | `scripts/check-cli-docs.mjs` | Needs the built binary; other branch subcommands are not checked here | test risk |

## Coverage limits

- Nothing was compiled, so type inference, trait bounds, macro expansion (clap derive, `json!`, `concat!`), borrow checking and lints are judged by reading only.
- The signature and struct scans are line-oriented heuristics. They skip names that occur more than once in one file (overloaded method names such as `run`, `get` and `record` across `impl` blocks), generic parameters, trait methods and macro-generated items. Arity changes on such names may be missed.
- I confirmed rather than re-derived the conflict resolutions of the web UI (TypeScript), the templates and the docs. I compared them by line sets, which ignores ordering and duplication inside one file.
- `Cargo.lock` was checked for names, versions, references and requested features. Checksums, `[patch]` and the transitive feature unification of third-party crates were not checked.
- I re-derived five fingerprints (three whole files and two block cross-checks via fixtures, with the CLAUDE block rebuilt from source). The other C01b fingerprints (the f7cc46d6 and 7601b97f entries, and the cursor, continue and claude rule files) were not re-derived.
- The hand-regenerated `answerTools.json` was checked for the entries and the `ax_seeding` schema only, not byte for byte against a generator run.
- Runtime behaviour (the P14 lease, the stdio loop timing, the SSE events) was traced in code, not exercised.
