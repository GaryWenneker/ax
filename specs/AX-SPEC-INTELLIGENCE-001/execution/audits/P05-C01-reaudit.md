# P05-C01 re-audit: corrective rounds P05-C01-B and P05-C01-A

Scope: `git diff 01b43b7d 27068292 -- crates docs site/src/content/docs` (P05-C01-B at `31e31304`, P05-C01-A at `b49572dd`, and their round records). I judged it against:
- the P05-R06 audit: findings F01–F14, the carried-finding table and the round-record items;
- OD-14, OD-15 and OD-18;
- P05 plan decisions 1–8;
- the round records `P05-C01-A.json` and `P05-C01-B.json`, including their `decided` and `for_recheck` items;
- SPEC P05, and threats T12 and T13.

I only read the code. Nothing was built, run or committed (owner rule).
ax: no MCP server and no `ax` command are available in this session, and the auditor may write only this file, so I recorded no offline events → `AX: UNPERSISTED`.

## Findings

| id | file:line | statement | failure scenario | sev | fix |
|---|---|---|---|---|---|
| P05-C01-A-F01 | ax-cli/tests/p05_selective_seeding.rs:524-531 (`a_reseed_in_recorded_cli_only_mode_writes_the_cli_surfaces`); ax-installer/src/cli_only.rs:297-318 (`reseed_cli_only`: "changes no MCP config"); ax-installer/src/cli_only.rs:371-401 (`withdraw_mcp_mode`, not called by the reseed); docs/INSTRUCTIONS.md:23 | The new F06 test cannot pass. `p.init("claude")` runs the MCP installer, and `install_claude_mcp` (targets.rs:682-691) writes `mcpServers.ax` into the project `.mcp.json`. After that, `ax configure --mode cli-only` only records the mode, and `ax policy sync --fix` only reseeds the instruction text. Nothing calls `remove_project_mcp_entries`, so `assert_no_mcp_surfaces(&p, "after the reseed")` fails on `.mcp.json`. The defect is real, not only in the test. The docs now say "run `ax policy sync --fix` … in either mode" after `ax configure --mode`. Before this change they pointed to `ax install --mode cli-only`, which withdraws the project MCP entries. | A team forbids MCP and follows the documented path: `ax configure --mode cli-only`, then `ax policy sync --fix`. The CLI-only instructions are written, but `.mcp.json` (and `.vscode/mcp.json`) still register the ax MCP server for the project, so agents keep reaching MCP (section 0.1). The P05 test suite fails at the boundary build. | **P3** | In the CLI-only half of the reseed that `ax init`, `ax upgrade` and `ax policy sync --fix` run, also withdraw the project MCP entries (`targets::remove_project_mcp_entries`, as `withdraw_mcp_mode` does) and report them. Alternatively, restore the docs advice (`ax install --mode cli-only`) and narrow the test, but the first option keeps the modes exclusive. |
| P05-C01-A-F02 | ax-cli/src/commands/preflight.rs:103-112 and ax-mcp/src/invoke.rs:13 (in-process `ax_mcp::call_tool`, no registration); ax-mcp/src/engine.rs:271-300 (offline worker startup and periodic sync); registration only in ax-cli/src/commands/offline.rs:194-197 and ax-mcp/src/server.rs:115,195 | The F02 fix registers the local principal check for `ax offline`, the stdio server and requests through the daemon's `handle_request`. It does not register it for the CLI's in-process tool runtime: `ax preflight`, `ax turn begin` and `ax tool` go through `invoke::call_tool`, and so do the offline worker that engine starts and the daemon's startup sync before its first request (round record `decided`). In those processes an event whose upload recorded a principal is denied as `submitter_unverifiable`. It is set aside in `conflicts/` with the receipt `Unauthorized`. | A remote client uploads an event that waits for a dependency. In a CLI-only project the next `ax preflight` runs the preflight sync in-process and denies the event as unverifiable, although the uploader is active. The remote client then sees a final `Unauthorized` receipt and may drop its copy. A person has to retry the event from `conflicts/`. This fails closed, so T12 holds, but legitimate remote work stalls. | P4 | Call `register_local_principal_check` once in `invoke::call_tool` (or in `McpEngine::new` before the offline worker starts), or once in ax-cli `main` for every command. Add a test of a deferred remote event followed by `ax preflight`. |
| P05-C01-A-F03 | ax-policy/src/ide_seed.rs:1797-1830 (`verify_cli_family`, :1810 `surface.baseline() \|\| symlink_metadata(&path).is_ok()`) vs ax-installer/src/cli_only.rs:326-347 (`existing_cli_targets`: "a file of the user's without the block is no evidence") | With no recorded integration list, the cli-only verify checks every CLI-only surface path that exists. A user's own shared file without the ax CLI block therefore fails with "missing AX CLI-only block". The reseed never adds the block to such a file, because `existing_cli_targets` does not count it. The MCP-mode verify uses `has_ax_block` for shared files (ide_seed.rs:1765). This case is now common: `record_cli_only_mode` records the mode but leaves the integrations unrecorded when none were recorded. | `ax install --mode cli-only --target cursor` runs in a repository that has its own `.claude/CLAUDE.md` or `.github/copilot-instructions.md`. From then on, `ax policy sync` and `ax policy sync --fix` report FAIL on that file and cannot repair it. | P4 | For unrecorded integrations, select a Block surface only when it holds the AX CLI block, and a File surface only when it exists, which is the same rule as `existing_cli_targets` and as the MCP `verified()`. Add a test with a user `.claude/CLAUDE.md`. |
| P05-C01-A-F04 | ax-cli/src/commands/init.rs:874-878 (no answer → `asked: false`, `chosen = defaults`), :932, :988 (`cli_only: integrations.mode == CliOnly`); ax-installer/src/cli_only.rs:228-232, :263-282 (`record_cli_only_mode`) | A7 deviation. A non-interactive `ax init` with no answer, in a project whose mode comes from the heuristic (an unrecorded CLI-only install), runs the CLI-only installer for the detected or saved IDEs. That installer now writes `agents.mode = "cli-only"` into `ax.json`, and creates the file and `.ax/` when they are missing, although nobody answered. | `ax init` in CI or a script, in a project from before the mode was recorded, changes `ax.json`. The value equals the effective mode, but A7 says init records nothing without an answer. | P4 | Record the mode in `ax install --mode cli-only` (the CLI command) only, not when `ax init` calls the installer. For example, pass a `record_mode` flag through `InstallOptions`/`install_cli_only_with_force`, or record it in `run_installer` only when it is not called from init. |
| P05-C01-A-F05 | ax-installer/src/cli_only.rs:297-318 (`reseed_cli_only` writes the selected targets and removes nothing); round record C01-B `for_recheck` item 1 | Plan decision 3 says that only selected integrations get surfaces and that an unmodified ax block of a deselected integration is removed on reseed. In cli-only mode the reseed never withdraws the CLI-only surfaces of an integration that is no longer selected. | `ax configure --integrations claude` runs in a cli-only project that had `cursor`. `.cursor/rules/ax-cli.mdc` stays after `ax policy sync --fix`. The instructions are stale, but no user content is lost (P05.D is partial in cli-only mode). | P4 | With recorded integrations, remove the unmodified CLI-only blocks and files of unselected integrations in the reseed, reusing the `remove_cli_block` and `remove_owned_file` logic of `remove_cli_surfaces`. |
| P05-C01-A-F06 | ax-policy/src/instructions/reference/vendors.rs:102-107 (`CLINE = ["cline"]`); round record C01-B `behaviour_change` | `antigravity` no longer selects `.clinerules`. Projects that recorded `antigravity` to get the Cline rules have no migration path. Before P05, `antigravity` was the only way to get them ("Cline / Antigravity"). | On the first version refresh after the upgrade, `seed_ide` withdraws ax's unmodified `.clinerules` content (it reports the removal), and the Cline user is left without ax instructions until they add `cline`. No user text is lost. | P4 | When `antigravity` is recorded and `.clinerules` holds an unmodified ax block, keep it once and print a notice to add `cline` (`ax configure --integrations …,cline`). Or record `cline` automatically in that case. Document this in the upgrade notes. |
| P05-C01-A-F07 | ax-installer/src/cli_only.rs:228-232, :263-282; ax-policy/src/config.rs:281-295 (the lock lives in `<dir>/.ax/`); cli_only.rs:827-845 (history) | `ax install --mode cli-only` now records the mode in whatever folder it runs in. This creates `ax.json`, `.ax/ax.json.lock` and the install history even when the folder is not an ax project. | Run from the home folder, it writes `~/ax.json` and appends `ide` events to `~/.ax/policy-history.jsonl`, which is the machine folder. | P5 | Record the mode only in an initialised project (`.ax/ax.db` present). Otherwise add a note asking the user to run `ax init` or `ax configure --mode cli-only`. |
| P05-C01-A-F08 | ax-memory/src/offline.rs:316-323 (`content_hash: None` → `Existing`) | A legacy (pre-P05) submitter record has no bound hash, so it matches any bytes. A new upload under that id is published and imported under the legacy record's grants, which belong to another uploader. | This needs a legacy record whose event has left the spool before `prune_submitters` (at least 600 s) removed the record, and an uploader who knows the id. The window is narrow and the grants are a remote client's, never the local authority. | P5 | Treat a hash-less record as `Conflicting` for a new upload. |
| P05-C01-A-F09 | ax-cli/src/commands/policy.rs:550-569 (CLI reseed uses `force`, not `force_ide`); doctor.rs:239-254 (`cli_memory_procedure` repair "ax install --mode cli-only"); ax-policy pack apply and the MCP policy tools (C01-B `for_recheck` items 2–4) | The remaining CLI-reseed inconsistencies. `--force-ide` does not replace an edited CLI block. One doctor repair still names the old command. Pack apply and the MCP policy sync only withdraw MCP in cli-only mode and report the CLI surfaces as missing; they do not write them. | A user runs `ax policy sync --fix --force-ide` and the edited CLI block stays. Doctor gives two different repair commands for the same project. | P5 | Pass `force \|\| force_ide` to the CLI reseed. Make the doctor repair `ax policy sync --fix`. Document that pack apply and the MCP tools leave the CLI-only text to the ax commands. |
| P05-C01-A-F10 | ax-policy/src/seeding.rs:2094 (`any_active`) with :1959 (`disk_state_with` without the lock condition) | P03-C01-F04 fix: `ensure_inactive` now also acts when only a non-primary body file of a deselected component exists. A file at that path that differs from ax's copy is moved to the inactive folder. One that equals the template is deleted. | A user's own file happens to sit at a deselected bundle's sibling path, without that bundle's primary file. It is moved, not lost. Very unlikely. | P5 | Act on non-primary files only when the lock records the component (as `retire_internal_locked` requires). |
| P05-C01-A-F11 | ax-mcp/src/tools.rs:2548 (doc) and :8694-8711 (test fixture) | Stale P04-C01-F03 wording ("the machine settings apply") remains after OD-18 (C01-A `for_recheck` item 1). The test still passes because the warning is synthetic. | Misleading documentation of the preflight notice. | P5 | Update the doc comment and the fixture to the OD-18 wording. |
| P05-C01-A-F12 | ax-mcp/src/remote/auth.rs:214-240 (`announced_keys`: the union of every announced server's keys) and :62-88 (`key_status` checks only id and fingerprint) | The local key check pools the keys of every announced server configuration. A key removed from the server it uploaded through stays Active while another announced server still has the same key. As in the server check, narrowing a key's projects or write flag is not seen as a revocation. | Removing a key from server A while server B still lists it. This needs an operator who shares key material between servers. | P5 | Match the event's project against `key.projects` (and `write`) and the announcing server's project root, or document that a key is revoked only when no announced server holds it. |

### Notes (not rated)

- `set_test_machine_config` and its thread-local are now compiled into production builds (`#[doc(hidden)] pub`). They do no harm, because nothing in production calls them. Consider `#[cfg(any(test, feature = "test-support"))]` later.
- OD-18 behaviour (a broken project `ax.json` means CLI only and offline off) is not described in the user docs. No existing page describes the old behaviour, so nothing is stale.

## F01 (P2) deep check: can a remote upload still get local authority or a revoked principal?

Code: `record_submitter_for` (ax-memory/src/offline.rs:280-326) inserts with `ON CONFLICT(key) DO NOTHING` and reports `Recorded`, `Existing` or `Conflicting`. `import_submitted_as` (ax-usage/src/offline.rs:794-817) refuses a `Conflicting` upload as `event_id_reused` before it publishes. `submitter_denial` (:352-387) fails closed on `submitter_unreadable`, on `submitter_mismatch`, on a revoked principal, and on a principal it cannot verify. Only an id with no record at all keeps the local authority.

| ordering | result |
|---|---|
| Two concurrent uploads of one new id, bytes A and B | The insert is atomic in SQLite, so exactly one record wins. The loser's bytes differ and get `Conflicting`, so it publishes nothing. If the loser's bytes reach the spool anyway (for example the record won but the publish lost), the import denies them as `submitter_mismatch`. Neither path gets the local authority. |
| Concurrent uploads with the same bytes and different principals | `Existing`: the first record's grants and principal apply. This is never an escalation, because the bytes are the ones the first uploader sent. |
| Upload after the id is already in the spool (pending, processing, synced, conflicts or rejected) | No record is written, and different bytes get `Collision` → `event_id_reused`. The same bytes give `AlreadyPublished`, and the existing authority applies. |
| A local event published between an upload's record and its publish | The remote publish collides. The import denies the local event as `submitter_mismatch`. It fails closed, and an attacker would have to know a random UUID. |
| The upload's publish fails after its record (too large, storage pressure, offline forbidden) | The record stays and nothing is published. A later upload with other bytes gets `Conflicting`. `prune_submitters` removes the record after ≥ 600 s. Nothing is applied. |
| A prune between record and publish | `SUBMITTER_MIN_AGE` = 600 s, and the publish follows the record without an intervening await on other work. Not reachable in practice. |
| A legacy record (bare submitter, no hash) | It applies to any bytes, so an upload of other bytes under that id gets `Existing`. The legacy record's remote grants apply, never the local authority. See F08 (P5). |
| A legacy record with a principal but no check registered | Denied, `submitter_unverifiable`. |
| A revoked principal: remote server process | The server's check runs (`set_principal_check`, server.rs:3537). `handle_request`'s local registration is `if_absent`, so it never replaces the server's check. |
| A revoked principal: `ax offline`, the stdio server, daemon requests | `LocalPrincipals` reads the global DB (clients, built-in sign-ins) and the announced configurations (keys with fingerprints). A store it cannot read gives `Unavailable`, so the event is denied. |
| A revoked principal: daemon startup sync, `ax preflight` / `ax tool` in-process, engine offline worker | No check is registered, so the event is denied as `submitter_unverifiable` (fails closed; F02 above covers availability). |
| A key re-created under the same id (F13) | A fingerprint mismatch gives `Revoked`. A legacy `key:<id>` record gives `Unavailable` while the id exists and `Revoked` once it is gone. |
| Remote upload under `Submitter::Local` | Not reachable. Every remote request is wrapped by `with_remote_caller` (server.rs:2637, :2702), so `submitter()` is remote there. |

Conclusion: **F01 is fixed.** No ordering I found applies a remotely uploaded event with the local authority or with a revoked principal. The remaining gaps are fail-closed availability issues (F02) and a hash-less legacy record (F08, P5).

## Status of the R06 findings

| finding | status | evidence |
|---|---|---|
| P05-R06-F01 (P2) | fixed | ax-memory/src/offline.rs:280-326 (insert-if-absent, `SubmitterClaim`), :366-375 (`submitter_mismatch`, `submitter_unreadable`); ax-usage/src/offline.rs:805-816 (refused before publish); tests offline_submitter.rs (three orders, including `tokio::join!`), offline_import.rs |
| P05-R06-F02 (P3) | fixed, with a residual | ax-memory/src/offline.rs:376-379 (no check → `submitter_unverifiable`); auth.rs:162-307 `LocalPrincipals`; registered in offline.rs:197, server.rs:115/195. In-process CLI tool paths are not registered (C01-A-F02, P4, fails closed) |
| P05-R06-F03 (P3) | fixed | cli_only.rs:228-232, :263-282 records `cli-only`; init.rs:932 keeps the project mode; ide_seed.rs:788 `project_mode`. Side effects: C01-A-F04, F07 |
| P05-R06-F04 (P3) | fixed | config.rs `KNOWN_INTEGRATIONS` + `INSTRUCTION_ONLY_INTEGRATIONS = ["cline"]`; targets.rs `instruction_only_report`; ide_choice.rs `is_known`; vendors.rs `CLINE = ["cline"]`; seeding_cli.rs subset test. Migration gap for `antigravity`: C01-A-F06 |
| P05-R06-F05 (P4) | fixed | installer/mod.rs `run_uninstall(keep_instructions)` → `uninit::remove_instructions`; main.rs `--keep-instructions`; help and docs updated; test `uninstall_removes_unmodified_instructions_unless_kept` |
| P05-R06-F06 (P4) | partial | `reseed_cli_only` from init.rs:250-256, upgrade.rs:133-141, policy.rs:550-569; `verify_cli_family`. Open: the project MCP entries stay (C01-A-F01, P3), the false verify failures (C01-A-F03), deselection (C01-A-F05), pack/MCP paths (C01-A-F09) |
| P05-R06-F07 (P4) | fixed (interim, as recommended) | doctor.rs `surface_status` "claims a newer ax; review the text"; `integration_check` degrades with `NEWER_REPAIR`. Keyed stamps stay in P14.A |
| P05-R06-F08 (P4) | fixed (OD-18) | ax-offline/src/config.rs `read_transports` → `cli_only()` for the project, `deny_all()` for the machine; `read_section` → offline disabled for unreadable or invalid files; warnings name only `ax.json`. Stale wording: C01-A-F11 |
| P05-R06-F09 (P4) | fixed | doctor.rs `recorded_integrations` uses `config::integrations` + `project_mode`; `surfaces`/`baseline_surfaces` come from `vendors::SURFACES`/`surfaces_for`; one verify for both modes |
| P05-R06-F10 (P5) | fixed | cli_only.rs:837-857 `note_created` / `created_by_ax` from the install history; test `a_shared_file_is_deleted_only_when_the_history_says_ax_created_it` |
| P05-R06-F11 (P5) | fixed | seeding_cmd.rs `IntegrationsChange::parse` before every action, recorded in `apply_alone`/`run_plan`/`remove_internal`; one JSON document (`plan_doc`); `--export` conflicts with `--integrations`/`--mode` |
| P05-R06-F12 (P5) | fixed | upgrade.rs `kept_entries` returns only `seed.kept`; managed.rs `Refresh::file_reason`; ide_seed.rs `seed_owned_file` and the installer's `write_file` use it |
| P05-R06-F13 (P5) | fixed | auth.rs `key_fingerprint`, `key_status`, `offline_principal` → `key:<id>:<fp>`; a legacy bare id is `Unavailable` while the id exists; OIDC documented |
| P05-R06-F14 (P5) | fixed | cli_only.rs tests `tempdir()` isolate; instructions_validation.rs `isolated_tempdir`; tools.rs tests; the ax-usage hook test is in its own binary (offline_submitter_revocation.rs); ax-mcp offline_local_revocation.rs holds one test |

## Status of the carried items that R06 marked open or partial

| finding | status | evidence |
|---|---|---|
| P03-C01-F04 | fixed | seeding.rs:2094 `any_active`; test `a_bundle_without_its_primary_file_is_still_switched_off_whole` (side note C01-A-F10) |
| P03-C02-A-F04 | partial (unchanged, P5) | The window between the outside check and the rename is still only documented |
| P03-C02-A-F06 | fixed | seeding_cmd.rs `remove_internal`: report printed, then `reindexed?` |
| P03-C04-A-F03 | fixed | ide_seed.rs test: the linked folders hold exactly the user's file |
| P04-C01-F01 | fixed | via R06-F01 |
| P04-C01-F02 | fixed (fails closed; availability residual C01-A-F02) | via R06-F02 |
| P04-C01-F03 | superseded by OD-18, fixed | via R06-F08 |

## Round-record items

| item | judgment |
|---|---|
| C01-A `decided`: registration at the top of `handle_request`; a daemon startup sync before the first request fails closed | Safe (T12 holds). The same gap exists in the in-process CLI paths, which matter more → C01-A-F02 (P4) |
| C01-A `decided`: fail-closed side effects accepted | Accepted. A denied event stays retryable in `conflicts/` |
| C01-A `decided`: a broken machine file disables offline | Accepted, consistent with OD-18 ("a broken machine file still forbids every transport") |
| C01-A `for_recheck`: stale P04-C01-F03 wording | Confirmed → C01-A-F11 (P5) |
| C01-A `for_recheck`: daemon startup sync | See the `decided` row |
| C01-B `behaviour_change`: antigravity no longer selects `.clinerules` | Correct per the vendor sources, but needs a migration notice → C01-A-F06 (P4) |
| C01-B `for_recheck` 1: cli-only reseed does not remove deselected CLI surfaces | Confirmed → C01-A-F05 (P4) |
| C01-B `for_recheck` 2: pack and MCP policy tools do not reach the CLI reseed | Confirmed, low impact → C01-A-F09 (P5) |
| C01-B `for_recheck` 3: `--force-ide` does not replace an edited CLI block | Confirmed → C01-A-F09 (P5) |
| C01-B `for_recheck` 4: doctor `cli_memory_procedure` repair | Confirmed → C01-A-F09 (P5) |

## Regression checks

- **Data safety.** No path deletes or overwrites user content without `--force`:
  - uninstall uses the uninit removal (unmodified ax content only);
  - a shared CLI file is deleted only with history evidence;
  - the CLI reseed refreshes only unmodified, stamped or legacy text;
  - `ensure_inactive` moves changed files and never deletes them (C01-A-F10 is about a file being moved).
- **CLI-only/MCP exclusivity.** Mostly holds: a recorded mode survives init, sync and refresh, and in MCP mode the seed withdraws the CLI family. Regression: the documented `configure --mode cli-only` + `policy sync --fix` path leaves the project MCP entries (C01-A-F01).
- **A7.** Deviation in non-interactive init for unrecorded cli-only projects (C01-A-F04). Interactive and answered paths are unchanged.
- **OD-14.** Unchanged: remote `ax_offline` status and import stay open to write grants, and gating in server.rs is untouched.
- **OD-17.** No default-listed schema changed: `tool_schemas.rs` is not in the diff, and the `tools.rs` changes are tests only. The delta is 0 characters, so the ceiling of 24,500 holds.
- **Secrets.** `key_fingerprint` is 16 hex characters of a SHA-256 of the stored hash, so it reveals nothing about the key. `announced_keys` and `grant_revoked_on_host` print nothing. Project-file warnings name only `ax.json`.

## Compile and clippy check (reading only)

I found no definite compile or clippy errors. Checked:
- `Principal.key_fingerprint`: every literal in the workspace has it (auth.rs ×3, oauth.rs, remote/server.rs); no other crate constructs `Principal`.
- `SubmitterClaim`: new enum; the only consumer compares with `==` (it derives `PartialEq`, `Copy`). `record_submitter` discards the value without a `must_use` warning.
- `Commands::Uninstall`: now a struct variant, and every match site uses `{ .. }` or binds `keep_instructions` (main.rs:2635, :3823, :3878, :3946).
- Exhaustive matches: `FileAction` (4 variants) in installer/mod.rs; `SurfaceKind` (3) in cli_only.rs, ide_seed.rs and doctor.rs; `Mode` (2) in doctor.rs.
- `IdeSeedResult` has `created`, `updated` and `kept`; `SyncResult` has `fixed` and `kept`; `TargetReport` is only built through `new`, which initialises `kept`.
- Dependencies and features:
  - `sha2 = "0.11"`: `Digest::digest(..).as_slice()` exists on the hybrid-array output, and `hex = "0.4"`, both already used in ax-mcp;
  - `tokio::sync::OnceCell` is covered by workspace `tokio` features `["full"]`;
  - `OnceCell: Default` makes `Arc::default()` valid;
  - `ax_global_db::global_db_path()` returns `anyhow::Result`, so `.ok()` works;
  - `ax_utils::paths::remote_runtime_dir()` returns `Option<PathBuf>`.
- Visibility:
  - `ax_mcp::remote::auth` and `remote::oauth` are pub;
  - `OAuthStore.pool` is pub (used by the auth.rs test);
  - `commands::uninit` is a pub module, and `remove_instructions`/`describe` are `pub(crate)`;
  - `ax_policy::instructions::sections` and `ide_seed` are pub, and `history::{note_written, read_events, latest, project_history_path}` are pub.
- clap: `conflicts_with_all = ["import", "integrations", "mode"]` names existing `ConfigureArgs` fields.
- clippy:
  - `|| async { open_and_init(path).await }` does not trigger `redundant_async_block`, because the call can have side effects;
  - the boxed-future closure in `LocalPrincipals::check` copies the pattern that `RemoteState::principal_check` already uses and that passed clippy (OD-16/17);
  - `hooks.then(hooks_home).flatten()` is clean.
- Borrow and type checks:
  - closure calls `rel(&file.path)` with `&PathBuf` coerce to `&Path`;
  - `key_status(rest, &self.api_keys.current())` deref-coerces to a slice;
  - `vendors::SURFACES` is a `&'static [_]` const, so the doctor's `Vec<&'static VendorSurface>` is valid.

Unverified risks: `Ax::init` plus the new `ax.json` written by `ax install --mode cli-only` in a fresh folder; the `RemoteConfig::validate` fixtures in tests (project root with `.ax/ax.db`), which I checked against `validate()` and which look valid.

## Tests

- **Will fail:** `a_reseed_in_recorded_cli_only_mode_writes_the_cli_surfaces` (C01-A-F01), on `.mcp.json` after `ax init` with claude in MCP mode.
- **Assertions match the code:**
  - offline_import.rs: mismatch, conflict, existing, unreadable, local;
  - offline_submitter.rs: order 1 (refused before publish, then `submitter_not_permitted: ax_spec_create`; `pairs` and `hash_of` both use `to_string_pretty`, so the hashes agree), order 2 (`submitter_mismatch`, conflicts), and the unverifiable test;
  - offline_submitter_revocation.rs;
  - the auth.rs unit tests (`key_status`, `LocalPrincipals`);
  - offline_local_revocation.rs;
  - the cli_only.rs tests (F03, F04, F06, F10);
  - the doctor tests;
  - the seeding_cli.rs tests (F04, F11);
  - p05 F03 and F05 tests;
  - the config.rs OD-18 tests (argument order project, machine checked).
- **The `tokio::join!` race test is not flaky.** Both uploads run on one task and interleave only at await points. Every interleaving ends in one of the asserted outcomes:
  - the winner is `Unauthorized` or `Deferred`;
  - the loser is `Conflict`;
  - nothing is `Accepted`.

  The SQLite insert decides the winner atomically, and `retry_locked` absorbs lock contention.
- **Isolation:** the global hook is set only in single-test binaries (ax-usage revocation, ax-mcp offline_revocation and offline_local_revocation). ax-memory offline_import.rs sets it in a multi-test binary, but only one of its tests records a principal, so the others never consult it. The ax-mcp lib unit tests call `handle_request`, which may register the local check process-wide. No lib test there imports a remote event with a principal.
- **Missing tests:**
  - a deferred remote event followed by in-process `ax preflight` (C01-A-F02);
  - an unrecorded cli-only verify with a user's shared file (C01-A-F03);
  - cli-only deselection (C01-A-F05).

## Acceptance criteria (P05) after the fixes

| criterion | result | basis |
|---|---|---|
| Optional groups independently toggleable at init and later | MET | Unchanged; F11 makes `configure` atomic and gives one JSON document |
| Essential instructions retained for active integrations | MET | `ESSENTIAL_IDS` and the AGENTS.md baseline; the cli-only baseline is verified (`verify_cli_family`) |
| Clean install possible | MET | Unchanged |
| Actual vendor discovery verified or limitation explicit | MET | vendors.rs `LIMITATION`; docs table updated for Cline and Antigravity; doctor derives from the table |
| No duplicated files or lost user modifications | MET | The mode no longer flips (F03); `.clinerules` follows `cline` (F04); shared files are deleted only with history evidence (F10). Notes: C01-A-F06 withdraws ax content, never user content |
| Learned Memory only instructed when enabled/permitted | MET | Unchanged; tests are now isolated (F14) |
| P05.D: only applicable and permitted instructions, stale ones removed | PARTIAL | Project MCP entries stay after a configure-driven switch to cli-only (C01-A-F01); stale CLI surfaces of deselected integrations stay (C01-A-F05) |
| P05.E: selected Claude Code, Codex, Cursor, Copilot, Cline and others | MET | Cline is selectable as an instruction-only integration |
| P05.G/H: validation, repair, idempotent reseed verified | PARTIAL | The new F06 scenario test fails (C01-A-F01); cli-only verify reports false failures without recorded integrations (C01-A-F03) |

## Verdict

**PASS.** No P0–P2 finding remains, and R06-F01 (P2) is fixed: no upload or import ordering applies a remote event with the local authority or a revoked principal. The findings are P0 0, P1 0, P2 0, P3 1 (C01-A-F01), P4 5 (C01-A-F02–F06) and P5 6 (C01-A-F07–F12).

C01-A-F01 must be fixed before the P05 boundary build, because its test fails. The fix should keep `configure --mode cli-only` + `policy sync --fix` exclusive by withdrawing the project MCP entries. F02–F06 should go into the same remediation, or be deferred with an owner decision.

`AX: UNPERSISTED`
