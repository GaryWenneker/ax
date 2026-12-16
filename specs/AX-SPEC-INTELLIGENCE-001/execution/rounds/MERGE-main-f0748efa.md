# Merge of origin/main f0748efae into claude/new-session-ei5m3p

- Branch head before the merge: `afbefe169`. Main head: `f0748efae` (472 commits ahead).
- Merge commit: `0d06e500a`.
- A trial merge gave 48 conflicting files. All 48 are resolved below.
- ax was DEGRADED during the merge. No offline events were written.
- Under OD-33, no cargo, npm, build or test was run. `rustfmt --check --edition 2021` was run on every resolved `.rs` file. Each file was checked in isolation, with child modules stubbed out.
  - All files pass, with two exceptions: `crates/ax-mcp/src/tools.rs` and `crates/ax-mcp/src/remote/server.rs` each report one diff.
  - Both diffs already exist, unchanged, in the branch's own version of the file (`git show :2:`). The merge did not introduce them.
- A repository-wide grep finds no conflict markers (`<<<<<<<`, `|||||||`, `=======`, `>>>>>>>` at line start).
- `crates/ax-web` and `crates/ax-desktop-client` are identical to origin/main.
- `SPEC.md`, `SPEC-AMENDMENTS.md` and the approved `docs/specs/**/SPEC.md` were not edited. The four new `docs/specs/*/SPEC.md` files come from main unchanged.

## The 48 files

| # | File | Resolution |
|---|---|---|
| 1 | `.github/workflows/ci.yml` | Main's version. The branch's `intelligence` feature is kept in the headless feature list (`minimal-grammars mimalloc replication orchestration intelligence admin semantic answer`). Kept with it: the branch's step "It also compiles without AX Intelligence" (`... orchestration admin semantic answer`), and its test, clippy and without-orchestration steps with `intelligence`. No triggers added; the workflows stay manual-only. |
| 2 | `.github/workflows/release.yml` | Main's version, with `intelligence` added to both headless feature lists so the release build matches `slim/Dockerfile`. No triggers added. |
| 3 | `Cargo.lock` | Main's lock plus the manual edits listed below. |
| 4 | `crates/ax-admin/web-ui/package.json` | Main's dependency versions and test script, with the branch's model tests appended: intelligenceModel, learnedMemoryModel, adminLogModel, governanceModel. |
| 5 | `crates/ax-admin/web-ui/src/pages.test.ts` | The tool list is the union of both sides, plus `ax_intelligence`, `ax_learned_memory` and `ax_admin`. |
| 6 | `crates/ax-admin/web-ui/src/pages.ts` | `PageId` and the page table hold both sides' pages: main's memory history, notes, intel, artifacts, preflight quality and environments, and the branch's intelligence-*, learned-*, `activity-admin-log` and `system-governance`. The Call log uses main's hint. `system-settings` names `ax_global_policy`. |
| 7 | `crates/ax-admin/web-ui/src/pages/index.tsx` | Both sides' page imports and routes. |
| 8 | `crates/ax-admin/web-ui/src/pages/overview.tsx` | Both tiles: the branch's Learned memory tile and main's Preflight quality PillarCard. |
| 9 | `crates/ax-admin/web-ui/src/pages/settings.tsx` | `NO_SETTINGS` holds `modules: { orchestration, learnedMemory }` (branch) and `sources` and `chat` (main). |
| 10 | `crates/ax-admin/web-ui/src/settingsModel.ts` | The modules type has `learnedMemory` (branch) and `sources` and `chat` (main). `LearnedMemoryFacts` is kept. SECTIONS holds both `learned` and `neural`. |
| 11 | `crates/ax-cli/src/commands/doctor.rs` | Main's functions (`agent_name`, `last_turn_check`, `self_repair`, ...), then the branch's test module. |
| 12 | `crates/ax-cli/src/commands/mod.rs` | Modules from both sides (`admin`, `admin_cmd`, `instructions_cmd`, `intel_cmd`, `intelligence`, `learned_memory`, ...), in rustfmt order. |
| 13 | `crates/ax-cli/src/commands/upgrade.rs` | The branch's `Option<IdeSeedResult>` reseed (`reseed_cli_only`), preceded by main's `ax_installer::targets::refresh_agent_hooks()`. |
| 14 | `crates/ax-cli/src/help_text.rs` | Both `LEARNED_MEMORY_LONG` (branch) and `STATUSLINE_LONG` (main). |
| 15 | `crates/ax-cli/src/main.rs` | Commands from both sides (Intelligence, Answer, Model, Artifact/Intel/Notes, ...). `Install` takes main's `no_statusline` and `shared_policy`; the branch's `Uninstall { keep_instructions }` is kept. Both sides had added a `Commands::Admin`; the two are merged into one variant (see "Changed shape"). The cmd-name arm and `names_admin` follow the merged variant, and a test assert was added. |
| 16 | `crates/ax-cli/tests/memory_parity.rs` | Both tests. |
| 17–26 | `crates/ax-installer/src/templates/cli_only_{agents_skill,agents_snippet,claude_rule,cline_rules,continue_rule,copilot_instructions,copilot_skill,gemini_snippet,windsurf_snippet}.md`, `cli_only_cursor_rule.mdc` | Each keeps the branch's `**Memory:** {{ax:memory_procedure}}` and `{{ax:offline_procedure}}`, followed by main's "**Answer model:**" paragraph. The blank line before that paragraph follows main: present in eight files, absent in gemini and windsurf. |
| 27 | `crates/ax-mcp/src/event_source.rs` | Both test tool lists. |
| 28 | `crates/ax-mcp/src/lib.rs` | Modules from both sides, in rustfmt order. |
| 29 | `crates/ax-mcp/src/remote/mod.rs` | Modules from both sides (`global_policy` and the branch's `intelligence_rest`, `tools_rest`, ...). |
| 30 | `crates/ax-mcp/src/remote/server.rs` | The details follow this table. |
| 31 | `crates/ax-mcp/src/server.rs` | Main's stdin thread and elicitation loop, verbatim. The branch's `StopTrainingOnExit` guard is installed before the stdin thread. The branch's error path uses `tools::error_value`, then `wrap_call_tool_result`, then `sent_text`. Both `refused_operation_reply` (branch) and `route_engine_reply`, `send_outs` and `send_value` (main) are kept. Call metadata carries the branch's `providers` and main's model fields. |
| 32 | `crates/ax-mcp/src/settings_tool.rs` | Main's audit wrapper around the branch's `settings_from(root, params, &identity, origin)`. Main's neural and source sections sit alongside the branch's Learned Memory section. The constants of both sides are kept. Test counts are 54 rows: 25 project, 10 orchestration and 19 learned. |
| 33 | `crates/ax-mcp/src/smart_output.rs` | Main's count early return, then the branch's providers metadata. |
| 34 | `crates/ax-mcp/src/tool_filter.rs` | The branch's registry-derived tiers. The snapshot lists in the tests gain main's `ax_project_memory`, `ax_artifact` and `ax_intel`. |
| 35 | `crates/ax-mcp/src/tool_schemas.rs` | The preflight schema has the branch's `externalChatId` and main's `ctx`, `used`, `modelJob`, `choice` and `modelWaitMs`. The remember schema uses main's descriptions plus the branch's `status` action. |
| 36 | `crates/ax-mcp/src/tools.rs` | The details follow this table. |
| 37 | `crates/ax-mcp/tests/catalog_payload_size.rs` | `MAX_CHARS` is raised to 25 000, with a comment. This ceiling has not been measured on the merged catalog (see the risks). |
| 38 | `crates/ax-mcp/tests/remote_admin.rs` | Both sides' tool lists. `ax_intel` comes before the branch's `ax_learned_memory` comment. The settings schema count is 54. |
| 39 | `crates/ax-memory/src/offline.rs` | The branch's version. Its transactional `remember_operation` already covers main's race-replay fix. |
| 40 | `crates/ax-offline/src/validate.rs` | Main's three-argument `check_credentials` and its snapshot functions. The branch's `find_event_credential` now calls `check_credentials(&value, "$", false)`. |
| 41 | `crates/ax-policy/src/ide_seed.rs` | The branch's generated blocks. Main's new paragraphs are added as macros: `capture_text!`, `topic_notes_text!` and `answer_model_text!`. "Capture" and "Topic notes" are placed after Memory in the Claude block and in `AGENTS_BLOCK_HEAD`. "Answer model" is placed after CLI-only in the Claude block and in `AGENTS_BLOCK_TAIL`. |
| 42 | `crates/ax-policy/templates/ide/claude/ax.md` | Main's Answer model paragraph, then the branch's "No transport works" paragraph. |
| 43 | `crates/ax-policy/templates/ide/cline/clinerules.md` | Same as 42. |
| 44 | `crates/ax-policy/templates/skills/startup/SKILL.md` | `seedVersion: 12`, one above main's 11 (the branch had 9), with the branch's `group: session-protocol`. |
| 45 | `site/src/content/docs/reference/mcp-server.md` | Main's rows plus the branch's `ax_learned_memory` row. The admin list names `ax_login`, `ax_global_policy` and `ax_learned_memory`. |
| 46 | `slim/Dockerfile` | Feature list `minimal-grammars mimalloc replication orchestration intelligence admin semantic answer`, with comments from both sides. |
| 47 | `slim/README.md` | Same feature list as 46. |
| 48 | `slim/build.sh` | Same feature list as 46. |

### `crates/ax-mcp/src/tools.rs`

Git's own diff3 produced 33 misaligned hunks in the test module. The file was therefore merged again with GNU `diff3 -m` from the three stages, which gave 11 hunks:

- **Preflight memories:** the branch's provider routing (`route_prompt_memories`), then main's extra recall on the answer model's search terms (`model_added`). Both `providers` and `modelContext` are added to the reply.
- **`remember`:** the branch's `action=status` check comes first, then main's `remember_inner` / `note_decision` split.
- **Helpers:** both the branch's `HOST_PROJECT_ID_ARG` and `memory_router`, and main's `checkpoint_turn`.
- **`recall` (port):** main's structure is kept: `countText`, the session/turn/file listing, `recall_explicit`, conversation turns, use weighting, `fuse_recall`, origins and titles. The branch's routing now applies only to a free-text request at hot depth with `memoryProviders.enabled`; it runs `route_recall` and then `apply_memory_filter`. Every other request goes to `recall_explicit`. The reply keeps the branch's additive `providers` field.
- **Memory forget:** main's `forget_use`, then the branch's `clear_reply_caches_after_purge` (`replyCachesCleared`).
- **`server_instructions`:** the branch's workflow-generated text. Main's "Answer model" paragraph (after directive capture) and "Project intelligence" paragraph (after the memory procedure) are added as literals.
- **The rest:** both sides' new functions and tests.

### `crates/ax-mcp/src/remote/server.rs`

GNU `diff3 -m` gave 10 hunks:

- **Tool tiers:** the branch's registry-derived tiers (`admin_tools()`, `capability::is_remote_*`) are kept.
- **Routes:** the branch's REST routes, then main's `/projects/{project}/events`.
- **`tool_permitted`:** main's `ax_project_memory`, `ax_artifact` and `ax_intel` arms, then the branch's learned-memory arm and registry check.
- **Policy scope:** main's `policy_scope_grant`.
- **Client scopes:** both sides' arms.
- **Remote MCP call:** both the branch's `audited` and main's `policy_grant`. The admin-mutation task now wraps `with_remote_caller(policy_scope_grant::with(...))` and restores the pinned client.
- **`read_only`:** the branch's registry form plus main's `ax_global_policy`.
- **Tests:** both sides' test modules.

## Registry entries for main's new tools (`crates/ax-capability/src/lib.rs`)

This file did not conflict. It still had to change: under the branch, every tier is derived from the registry, and every schema and dispatch arm must have an entry (`capability_coherence`, `registry_tier_tests`). The entries follow main's literal lists:

- `ax_answer`: Context tier, Unlisted. Client scope is `memory:read` to read and `admin:nodes` for `backend`/`test`. `PerAction("answer_backends_writes")`, native `answer`.
- `ax_project_memory`: ContextGated, Core, policy-referenced. Client scope `memory:read`/`memory:write`. Native `notes`.
- `ax_artifact`: same as `ax_project_memory`, with native `artifact`.
- `ax_intel`: ContextGated, GatedByDesign, policy-referenced. Client scope `memory:read`/`memory:write`. Native `intel`.
- `ax_neural_model`: Admin, Unlisted, placed after `ax_offline`. Client scope `context:read`/`admin:nodes`. Native `model`.
- `ax_delivery`: Admin, Unlisted, placed after `ax_settings`. Native `delivery`; `replay` is refused remotely.
- `ax_neural_search`, `ax_neural_rank`, `ax_neural_predict`, `ax_neural_explain`, `ax_neural_model_list`, `ax_neural_model_status`: moved from local-only to the Admin tier after `ax_neural_status`, as main's `ADMIN_TOOLS` now lists them.
- `ax_global_policy`: `RemoteOnly("global_policy_actor")`.

The remote order of the admin tier is now main's `ADMIN_TOOLS` order, followed by the branch's `ax_intelligence`, `ax_learned_memory` and `ax_admin`.

The test snapshots were updated to match:

- `OLD_CONTEXT_TOOLS` gains `ax_answer`.
- `OLD_ADMIN_TOOLS` gains main's additions.
- The `tool_permitted` skip list gains the three ContextGated tools.
- `write_args` gains main's tools.
- The remote-only definition list gains `remote::global_policy::definition()`.

## Manual `Cargo.lock` edits

The base is main's lock. These edits were made by hand:

- **New path packages** (version 2026.3.0, in sorted position):
  - `ax-bench`: anyhow, ax-capability, ax-core, ax-db, ax-mcp, ax-memory, ax-neural, ax-remote-client, ax-training, ax-utils, axum, blake3, clap, serde, serde_json, sqlx, sysinfo, tempfile, tokio, tower.
  - `ax-capability`: serde_json.
  - `ax-intelligence`: async-trait, ax-db, ax-utils, blake3, keyring, regex, "reqwest 0.12.28", serde, serde_json, sqlx, tempfile, "thiserror 1.0.69", tokio, zeroize.
  - `ax-knowledge`: ax-db, ax-memory, ax-offline, ax-usage, ax-utils, blake3, chrono, serde, serde_json, sqlx, tempfile, tokio, unicode-normalization.
  - `ax-training`: ax-db, ax-knowledge, ax-memory, ax-utils, blake3, libc, serde, serde_json, sqlx, tempfile, tokio.
- **Dependencies added to existing entries:**
  - ax-cli: + ax-intelligence, ax-knowledge, ax-training.
  - ax-mcp: + ax-intelligence, ax-knowledge, ax-training.
  - ax-installer: + ax-policy.
  - ax-offline: + ax-capability.
  - ax-policy: + ax-capability.
  - ax-remote-client: + ax-capability.
- **Third-party versions** all exist once in main's lock: keyring 3.6.3, zeroize 1.9.1, unicode-normalization 0.1.26, chrono 0.4.45, libc 0.2.191, tempfile 3.27.0, axum 0.8.9, tower 0.5.3, sysinfo 0.40.5. reqwest and thiserror have more than one version in the lock and are named as 0.12.28 and 1.0.69.
- **Checks run by script:**
  - Every workspace member is in the lock.
  - Every path package's dependency list matches its `Cargo.toml`.
  - There are no cycles among the 45 path packages.
- `cargo` will still rewrite the lock if anything differs, and it will verify the checksums.

## To regenerate or measure at the build

- **`Cargo.lock`:** let `cargo` confirm it; `cargo metadata` is enough.
- **Capability-generated instruction texts** (`ax_policy::instructions` tool reference, REST reference, remote note and compact bootstrap): they now include main's tools. Fixtures that pin them need regeneration, for example `crates/ax-policy/tests/fixtures/instructions_reference_outline.txt` and any generated site reference pages. The CLI docs check (`scripts/check-cli-docs.mjs`) also needs a run, because `ax admin` changed shape.
- **`ide_seed` legacy fingerprints** (FNV-1a over normalized text): main-era seeded blocks and templates have no fingerprints yet. Without them, an upgrade may treat main-era seeded text as user text. `INSTRUCTIONS_VERSION` was not bumped.
- **`crates/ax-mcp/tests/catalog_payload_size.rs`:** measure the merged default catalog, then set `MAX_CHARS` to the measured size plus margin.
- **Crate versions:** the branch crates (ax-bench, ax-capability, ax-intelligence, ax-knowledge, ax-training) are at 2026.3.0; main's crates are at 2026.13.3. `scripts/set-version.py` aligns them, and the lock follows.

## Branch features that changed shape

- **`ax admin`:** main's `Commands::Admin` (the AX Admin interface: port, no_open, allow_sleep, verbose, and the `ax_admin::cli` subcommands) and the branch's `Commands::Admin { action: AdminCommands }` (`log`, `governance`) are now one variant.
  - The interface flags exist only with the `admin` feature. `AdminCommands` gains a flattened `Interface(ax_admin::cli::Command)`.
  - `ax admin log|governance` reaches `admin_cmd`. Any other form reaches `commands::admin::run`.
  - Without the `admin` feature, a bare `ax admin` is an error.
- **`ax_recall` routing:** main replaced `search` + `apply_memory_filter` with `recall_explicit` and post-processing. Routing now applies only where it applied before (free text at hot depth), and everything else is main's path.
  - The P12.E test `recall_with_routing_off_is_byte_identical` now compares keys and match ids against `recall_explicit`, not bytes. Main's reply adds `title`, `createdAt` and origins, so the old byte comparison could no longer hold.
- **stdio server loop:** main's new loop owns stdin and EOF. The branch's stop-training guard lives for the whole of `run` and drops on return.
- **`ax upgrade`:** main's agent-hook refresh runs before the branch's CLI-only reseed.
- **`ax_settings`:** the branch's settings run inside main's audit wrapper.
- **Remote tiers:** main's six Neural Intelligence read tools are remote admin tools now. They were local-only under the branch's registry.

## Compile risks

- **`ax-cli/src/main.rs`:** the merged `Commands::Admin` uses fields that exist only under `cfg(feature = "admin")`, and `#[cfg_attr(feature = "admin", command(long_about = ...))]`. Check clap's derive with and without `admin`.
- **`tools.rs` `recall`:** the routed branch uses `ax_memory::provider::route_recall(Some(&router), ...)`, a borrow of a local `Router`, while `filter` is borrowed. `recall_providers` is an `Option<RouteMeta>`, and `json!` serializes it as before.
- **`remote/server.rs`:** the admin-mutation task moves `policy_grant` into the spawned future, alongside `submitter` and `uploader`; check that it is `Send + 'static`. The tests now call `crate::remote::global_policy::definition()`, `crate::model_tool::WRITE_ACTIONS` and `crate::intel_tool::{ARTIFACT,INTEL}_WRITE_ACTIONS`; these need to be reachable from the test module.
- **`server.rs`:** `StopTrainingOnExit` is placed before main's stdin thread, so check that nothing moved it.
- **Test counts** may be off by the new entries. Candidates are the registry, catalog and capabilities counts, the `remote_admin` settings count, and the tool_filter and remote_admin snapshots.
- **Branch tests that pin instruction text or block outlines** (`ide_seed`, `instructions_validation`, the reference outline) will see main's new paragraphs.
- **`catalog_payload_size`:** the ceiling was set without a measurement.
- **Lock:** an omission in a hand-written entry shows up as a `cargo` lock rewrite, not as a compile error.
