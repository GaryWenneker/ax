# P05-R06 audit: integration, security, regression, specification

Scope: `git diff f44df444 966948c7 -- crates docs site/src/content/docs` (P05-R01..R05 and R04b). I judged it against:
- SPEC P05, section 3 "Selective seeding", section 0.1 and threats T12 and T13;
- P05 plan decisions 1–8, the carried findings and the acceptance mapping;
- OD-14 and OD-17;
- the `decided` and `for_R06` items in the round records P05-*.json.

I only read the code. Nothing was built, run or committed.
ax: MCP not connected and no ax tools used → `AX: UNPERSISTED`. I wrote no offline events because the auditor may write only this file.

## Findings

| id | file:line | statement | failure scenario | sev | fix |
|---|---|---|---|---|---|
| P05-R06-F01 | ax-usage/src/offline.rs:790-800 (`import_submitted_as`: check `held_by_spool`, then `record_submitter_for`, then `publish_bytes`); ax-memory/src/offline.rs:241-254 (upsert, last writer wins), :301-306 (`submitter_denial`) | When the submitter record's `content_hash` differs from the event's hash, `submitter_denial` returns `Ok(None)`. The event then counts as having no remote submitter, so it is applied with local authority. Recording the submitter and publishing the bytes are two separate steps with no lock around them, and both requests run under the shared project read lock. | Two remote `ax_offline import` requests, from two sessions or engines, carry the same new event id with different bytes A and B. Both pass `held_by_spool`. Both upsert the record, and B's hash is written last. A is published first, and B gets `event_id_reused`. At import the record says hash B and the spool holds A, so the check returns "no submitter". A `memory:write` client's `spec.*`, `plan.*` or `context.updated` event is then applied with local authority. This re-opens P04-R05-F01 (T12) through a race the client controls. | **P2** | Fail closed on a hash mismatch, for example with `submitter_mismatch` mapped to `Unauthorized`. Or insert only when no record exists and refuse the publish when the stored hash differs. Or hold one spool/project lock around both the record write and the publish. Add a concurrent-upload test. |
| P05-R06-F02 | ax-memory/src/offline.rs:308-314 (the principal check runs only when `principal_check()` is set); the hook is registered only in remote/server.rs (~3536) | R04b decided that a local sync skips the revocation check. The record keeps the principal, but in a process with no hook the check is skipped silently and the stored grant is used. | A client uploads deferred events and is then revoked. `ax offline sync` or a stdio preflight auto-import in a local process applies them with the revoked client's grants. T12 requires revocation to be checked at import. | P3 | When a record has a principal and no check is registered, deny with `submitter_unverifiable` and keep the event pending until a remote-capable import runs. Alternatively, register a local check against the global clients and keys stores in the CLI and stdio server. |
| P05-R06-F03 | ax-installer/src/cli_only.rs:193-265 (`install_cli_only_with_force` → `withdraw_mcp_mode`; no `record_integrations` outside the tests at ~1611); ax-cli/src/commands/init.rs:892-906 (`record_ide_choice` always writes `mode`) | `ax install --mode cli-only` withdraws the MCP surfaces but does not record `agents.mode = cli-only`. An interactive `ax init` records `mode: mcp`. | A project is initialised interactively, which records mcp, and then `ax install --mode cli-only` is run because MCP is forbidden. The next `ax upgrade`, `ax policy sync --fix` or policy pack apply calls `seed_ide`. Because the mode is recorded as mcp, it runs `withdraw_cli_family` and seeds MCP instructions again. The agents are again told to call MCP tools in an environment where MCP is prohibited, which conflicts with section 0.1. | P3 | Record `Mode::CliOnly` in `install_cli_only` or in `run_installer` when `cli_only` is set, keeping the recorded `ides`. Or have `seed_ide` refuse to change mode, and warn, when the installed surfaces contradict the recorded mode. |
| P05-R06-F04 | ax-policy/src/config.rs:618-632 (`KNOWN_INTEGRATIONS` has no `cline`); instructions/reference/vendors.rs:105 (`CLINE = ["antigravity","cline"]`) | The vendors table selects `.clinerules` by `cline`, but `cline` is not an id that can be recorded, because `validate_integrations` rejects it. In practice only `antigravity` selects the file. This is the R0x `for_R06` "Cline has no integration id" item. | A Cline user records a selection such as `claude` with `--integrations`, `ax configure` or an init answer. `Plan::want` returns `Remove` for `.clinerules`, and ax withdraws the user's working Cline instructions. The user cannot select Cline. P05.E names Cline as a seeded surface. | P3 | Add `cline` to `KNOWN_INTEGRATIONS` and `ax_installer::TARGETS` as an instructions-only target whose MCP step is a no-op with a note. Keep the equality test. Alternatively, leave `.clinerules` alone when no selection could have chosen it. |
| P05-R06-F05 | ax-installer/src/targets.rs:310 (`uninstall_all`); docs/INSTRUCTIONS.md | Plan decision 5 says that uninstall also removes the instruction surfaces. `ax uninstall` removes only the MCP configs, while `ax uninit` removes both kinds. | A user runs `ax uninstall` and expects AGENTS.md and the other ax blocks to be gone, as the docs imply. They stay, and they tell agents to call a server that is no longer configured. | P4 | Call `remove_ide_surfaces` and `remove_cli_surfaces` from uninstall, or record the deviation and correct the docs. |
| P05-R06-F06 | ax-policy/src/ide_seed.rs ~1420 (`seed_ide`) and ~1648 (`verify_ide_bootstrap`) in recorded cli-only mode | In a recorded cli-only mode, the seed withdraws the MCP surfaces but writes no CLI surfaces, and verify reports no checks. | `ax configure --mode cli-only` is followed by `ax policy sync --fix`. The MCP blocks are removed, no CLI-only text is written, and sync reports OK. Agents have no instructions until `ax install --mode cli-only` is run. | P4 | In cli-only mode, have `seed_ide` call the CLI-only writer, or have verify report the missing CLI surfaces as degraded. |
| P05-R06-F07 | instructions/managed.rs (`stamped_state` returns KeptNewer for an unmodified block with a version above the current one); ax-cli/src/commands/doctor.rs (kept-newer counts as operational) | The stamp sha is an unkeyed blake3, so anyone can forge one. A block stamped `v=999` with a correct sha is never refreshed or removed. It is reported as "written by a newer ax", and doctor does not count it as degraded. | A malicious commit or dependency plants an ax block with injected instructions and stamps it `v=999` (T13). Refresh, `ax uninit` and upgrade keep it indefinitely, and doctor stays green. | P4 | Until keyed stamps arrive in P14.A, have doctor warn on kept-newer blocks above the known maximum version, with wording such as "claims a newer ax; review the text". |
| P05-R06-F08 | ax-offline/src/config.rs (`Layer`: a broken project ax.json falls back to the machine settings with a warning) | This is the P04-C01-F03 fix direction. An unparseable project file drops the project's transport prohibitions. | A project forbids MCP in ax.json, and a merge conflict leaves the file invalid. ax then allows MCP and only warns. This is in tension with section 0.1, "never try a prohibited interface". | P4 | Get an owner decision. Otherwise fail closed for the restrictions in the project layer, treating a broken file as "everything forbidden except CLI" or refusing. |
| P05-R06-F09 | ax-cli/src/commands/doctor.rs (`ide_bootstrap_checks`: a hard-coded `surfaces` table and its own `recorded_integrations`) | The surface table duplicates `vendors::SURFACES` / `surfaces_for`. The local reading of the integrations ignores the cli-only install heuristic. | A future vendors row changes. Doctor then checks the wrong file, or misses one, and reports health that the seed does not match. | P4 | Derive the doctor checks from `vendors::surfaces_for` and `config::integrations`. |
| P05-R06-F10 | ax-installer/src/cli_only.rs (`remove_cli_surfaces` / `remove_cli_block` pass `created_by_ax: true` for shared files) | Shared files such as AGENTS.md and .claude/CLAUDE.md are treated as created by ax on removal. | A user-created file that holds only whitespace and the ax CLI block is deleted by `ax uninit`, not emptied. The user loses very little, but it is not the "never delete a user file" rule. | P5 | Pass `created_by_ax` from the install history, as the MCP path does. |
| P05-R06-F11 | ax-cli/src/commands/seeding_cmd.rs (`configure_integrations` runs before the other actions) | `--integrations` is recorded before group or selection validation. With `--json`, two documents are printed. | `ax configure --integrations claude --enable-group bogus --json`: the integrations are saved and then the command exits with 9. A JSON consumer gets two documents. | P5 | Validate everything first, and write one combined JSON document. |
| P05-R06-F12 | ax-cli/src/commands/upgrade.rs ~41-50 (`kept_entries` filters "(edited; kept"); the `Refresh::reason` text | The filter matches a string that nothing produces any more. "edited inside the ax block" is also used for whole files. | Dead code, and misleading wording for whole-file surfaces. | P5 | Remove the filter and use "edited by you" for whole files. |
| P05-R06-F13 | ax-mcp/src/remote/auth.rs (`principal_status`: `key:<id>` is checked by id; `oidc:` is always Active) | An API key re-created under the same id counts as the old principal. OIDC principals cannot be revoked at import (documented). This is an R04b `for_R06` item. | A revoked key id is re-issued, and the old holder's deferred events are then applied. This needs an operator to reuse an id. | P5 | Bind the key principal to a creation nonce or hash. Document OIDC as revocable only at the identity provider. |
| P05-R06-F14 | ax-installer cli_only tests, ax-policy/tests/instructions_validation.rs, ax-mcp tools tests | These tests do not isolate the home folder, so the Learned Memory section follows the developer's real `~/.ax/config.json`. The ax-usage `offline_submitter` test sets a process-global hook in a binary with several tests. | A developer with Learned Memory enabled sees different seeded text, which may break assertions. Interference between tests through the hook is unlikely today. | P5 | Use the `select()` / `set_test_machine_config` isolation, or `common::isolate`, everywhere the seeded text is asserted. |

### Notes and open questions (not rated)

- Re-selecting after init: `prepare_ide_history` establishes unselected absent surfaces as "removed" when `.ax/ax.db` exists. If a project's history records a surface as removed, a later selection may be skipped by `leave_absent`. The logic is unchanged from before P05. I did not confirm whether `Ax::init` (init.rs ~337) creates the database after the seed step (~249). Worth a test, at most P4.
- Seeded text keeps the default transport order (`for_R06`): acceptable. The workflow text (workflow.rs ~178) tells agents to honour forbidden transports and to read `ax status`. This is consistent with OD-15, and the configured order is reported at runtime.

## Compile and type check (reading only)

I found no definite compile or clippy errors. Checked:
- every `Request` literal ends with `..Default::default()`;
- `Option::is_none_or` is already used in the workspace;
- `Markers` is `Copy`, and `LoadedTransports` is `Clone` with public fields;
- `StampState`, `Removal` and `Refresh` derive `PartialEq`, and every match over them has a catch-all arm or is exhaustive;
- ax-policy depends on ax-memory, and ax-memory does not depend on ax-policy, so there is no cycle;
- `futures-util` is a dependency of ax-memory;
- the crates are edition 2021, so a plain `set_var` in the tests compiles;
- `#[allow(clippy::too_many_arguments)]` is present on the 8-parameter functions;
- `ide_seed` and the `remote` module are public as the integration tests need, and `vendors::SURFACES` is public.

Unverified risk: instructions_cli_tests.rs (C01-F05) now feeds the seeded texts to the clap command checker. A command written in an existing template that clap does not accept would fail that test.

## Tests

- New tests:
  - ax-cli/tests/p05_selective_seeding.rs, isolated with `common::isolate`;
  - ax-policy/tests/p05_seeding_scenarios.rs: a private home set through `init_array`, CRLF refresh/removal and the installer Continue file. I recomputed the legacy fingerprints and they match;
  - ax-mcp/tests/offline_revocation.rs, with one test per binary;
  - ax-usage/tests/offline_submitter.rs;
  - seeding_cli.rs additions.
- The ide_seed unit tests use `select()` with the machine config isolated.
- Missing tests:
  - a concurrent same-id upload (F01);
  - a local sync of a revoked principal's events (F02);
  - an `ax install --mode cli-only` followed by an upgrade (F03);
  - `.clinerules` under a non-antigravity selection (F04).
- Test C04-A-F03 (~2816) still checks only the legacy file in the linked claude/cursor folders.

## MCP default payload (OD-17)

`ax_seeding` is `Unlisted` (ax-capability/src/lib.rs ~450), so its new description and properties (`enableGroups`, `disableGroups`, `ides`, `mode`, action `integrations`) are not in the default tools/list. No schema in the default list changed. The default list is unchanged and stays under the 24,500 ceiling.

## Remote gating (OD-14)

- `seeding_writes` (server.rs ~1896) requires `share:write` for `apply`, and for `import`/`remove_internal` when they are not dry runs. `integrations` is read-only (event_source.rs).
- `ax_offline` stays open to write clients, as OD-14 decides.
- The principal is bound per request through `with_remote_caller`.
- Errors and status do not expose secrets or paths: the transport warnings hide paths, and the principal is stored as an id, never a token.
- T12 is weakened by F01 and F02.

## Acceptance criteria

| criterion | result | basis |
|---|---|---|
| Groups can be toggled at init and later | PASS | `--enable-group`/`--disable-group` on init and configure; MCP `enableGroups`/`disableGroups`; a group enable forces dependencies. There is no interactive group picker (note) |
| Essential content retained | PASS | `ESSENTIAL_IDS` (`ax`, `ax-cli`) cannot be disabled; the AGENTS.md baseline |
| Clean install | PASS | Seeding follows the recorded selection; history `withdrawn`/`removed`; CRLF and link safety |
| Vendor discovery limitation explicit | PASS | vendors.rs `LIMITATION`, the table in docs/INSTRUCTIONS.md, doctor `vendor_discovery` |
| No duplicated files, no lost user modifications | PARTIAL | The block and file safety holds: KeptModified, KeptLink, Outside, EOL kept. F03 (the mode flips back to MCP) and F04 (`.clinerules` withdrawn) remove ax content the user relies on. F10 is minor |
| Learned Memory only when enabled | PASS | `learned_memory_enabled`: the machine decides and the project may only restrict |
| P05.E vendor surfaces | PARTIAL | Cline cannot be selected (F04) |

## Carried findings

| finding | status | evidence |
|---|---|---|
| P03-C01-F03 | fixed | remote/server.rs client-scope test covers `remove_internal` |
| P03-C01-F04 | partial | seeding.rs `whole_removal` and `record_lock` (ax-own bytes) are fixed; `ensure_inactive` is still per file |
| P03-C01-F05 | fixed (unverified run) | instructions_cli_tests.rs `texts()` includes the seeded texts |
| P03-C01-F06 | fixed | instructions/legacy.rs `without_lifecycle_after_end`; cli_only.rs ~632; ide_seed.rs ~903 |
| P03-C01-F07 | fixed | managed.rs `append_block` uses the dominant EOL (~298) |
| P03-C02-A-F02 / F03 | fixed | managed.rs `resolve_within`, `link_target`, `dangling_target` (~593), `MAX_LINK_HOPS = 8` |
| P03-C02-A-F04 | partial | Placement is rechecked before the rename; the remaining openat window is documented (~324-392) |
| P03-C02-A-F06 | open | seeding_cmd.rs ~463: the reindex `?` still returns before the report is printed |
| P03-C03-A-F03 | fixed | managed.rs `prepare_parent` refuses a dangling linked folder (~421) |
| P03-C03-A-F04 | fixed | policy.rs ~564-584 `kept_outside` / `ide_fail_count`; ide_seed.rs ~1679 |
| P03-C03-A-F05 | fixed | cli_only.rs ~222, ~438 |
| P03-C04-A-F01 | fixed | ide_seed.rs ~557; test ~2830 |
| P03-C04-A-F02 | fixed | `Plan.history_outside`, `prepare_ide_history` ~1317; test ~3414 |
| P03-C04-A-F03 | partial | Test ~2816 checks only the legacy file in the linked folders; only ~2790 checks that the count is 0 |
| P04-R05-F05 | fixed | spool.rs `refresh_protocol`, v5 stamp, `LEGACY_PROTOCOLS` (fingerprints recomputed and matching) |
| P04-R05-F07 | fixed | validate.rs `MAX_CAPTURE_AGE_MS` clamp |
| P04-R05-F08 | fixed | tools.rs `operation_status` returns `id_taken` |
| P04-R05-F09 | fixed | `remember_operation` refuses a committed operation whose memory was deleted; `count_committed` |
| P04-C01-F01 | partial | The submitter is bound to the content hash, but a mismatch fails open (F01) |
| P04-C01-F02 | partial | The revocation check is wired into the remote server; a local import skips it (F02) |
| P04-C01-F03 | fixed, direction questioned | A broken project file falls back to the machine settings (F08) |
| P04-C01-F04 | fixed | `CACHE_SETTLE` = 3 s |
| P04-C01-F05 | fixed | `ax_status` transports section; `prune_submitters` |

## Round-record items

| item | judgment |
|---|---|
| R04b `decided`: a local sync skips the revocation check | Not acceptable as is → F02 (P3) |
| `for_R06`: Cline has no integration id | Confirmed defect → F04 (P3) |
| `for_R06`: the seeded text keeps the default transport order | Acceptable (see the notes) |
| R04b: a key re-created under the same id; OIDC | F13 (P5) |

## Verdict

**FAIL.** The findings are P0 0, P1 0, P2 1 (F01), P3 3 (F02, F03, F04), P4 5 (F05–F09) and P5 5 (F10–F14). F01 must be fixed before P05 closes. F02–F04 should be fixed in the same remediation, or deferred with an owner decision recorded.
