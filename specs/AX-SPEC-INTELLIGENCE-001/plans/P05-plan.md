# P05 plan: selective seeding and vendor integration

Spec: rev 1.1, P05.A–H; §3 "Selective seeding". ADRs:
- 007: JSON config; the machine decides, the project restricts
- 010: audience, managed blocks

Threat: T13, the instruction channel.

Inputs:
- P01-D (F301–F314)
- the P03 and P04 carried findings, listed below

Date 2026-12-06. Status: implementation plan under the approved spec.

## Facts this plan rests on (explore map at `c8f84441`)

- **Rules and skills already have selective seeding.** There is one catalog, the selection lives in `ax.json` → `policy.seeding`, and profiles are clean/recommended/full/custom/existing. Other pieces:
  - a hash lock;
  - the init picker;
  - `ax configure` / `ax rules|skills`;
  - the `ax_seeding` MCP tool;
  - `audience: internal`.
- **Groups are not toggleable.** `group:` is only a display category (5 of about 173 templates declare it), and `Request` has no group toggle.
- **F301 is open.** `seed_ide` writes every vendor surface whatever `agents.ides` says. `agents.ides` drives only the MCP config, and only during `ax init`.
- **F303 is open.** Nothing removes ax instruction blocks or files: not `uninit`, not `uninstall`, not IDE deselection. `managed.rs` has no remove function.
- **F307 is open.** No Learned Memory instruction text exists. The vault memory procedure is unconditional and mandatory in verification. `memoryProviders.providers.learned` (default false) is read by nothing in instruction generation.
- **F309 is open.** CLI-only mode is not persisted, so `ax init`/`ax upgrade` write the MCP blocks next to the CLI-only blocks.
- **F310 is open.** Vendor discovery is unverified everywhere; only repository docs and comments make claims, and some locations are not written at all. Cline has no MCP target, and a `.clinerules/` folder is skipped in MCP mode.
- **Whole files are overwritten on drift.** Dedicated ax files (`.cursor/rules/ax.mdc`, `.claude/rules/ax.md`, …) are refreshed whenever their content differs, so edits are lost.
- **Validation is partial.** `ax doctor` has no IDE-bootstrap check, and `ax policy check` covers Cursor only.

## Carried findings (texts recorded here; they were recorded only by id before)

From P03:
- **C01-F03 (P4):** the remote seeding gating test does not cover `remove_internal`.
- **C01-F04 (P4):** per-file removal can leave a partial skill bundle, and `record_lock` can record the hash of a sibling the user changed.
- **C01-F05 (P4):** hand-written CLI command sentences remain in `workflow.rs`. The seeded templates are not inputs to the clap checker.
- **C01-F06 (P5):** old Windsurf/Gemini snippets put the lifecycle line after the end marker.
- **C01-F07 (P5):** in CRLF files, `append_block` writes the separator and the block with LF only.
- **C02-A-F02 (P4):** `link_target` cleans `..` lexically. A leading `..` is dropped, and a `..` after a linked folder resolves differently from the OS, so a dangling link can be written to the wrong in-project path.
- **C02-A-F03 (P4):** a chained dangling link (A → B in the project → missing outside) is replaced by a regular file at B, which destroys the user's link B.
- **C02-A-F04 (P5):** there is a window between the outside check and the atomic write. It needs a concurrent local attacker who swaps a folder for a link.
- **C02-A-F06 (P5):** when the policy reindex after `--remove-internal` fails, the error returns before the removal report is printed.
- **C03-A-F03 (P4):** a dangling `.claude` link counts as inside the project. `create_dir_all` then fails with EEXIST and stops the whole seed.
- **C03-A-F04 (P4):** `ax policy sync --fix` keeps failing verification for a file that was kept because it lies outside the project.
- **C03-A-F05 (P5):** with `.clinerules` linked outside, the CLI-only note says the rules "went to" `.clinerules/ax-cli.md`, which was not written.
- **C04-A-F01 (P5):** a legacy Cursor rule that was skipped because it lies outside the project is not reported.
- **C04-A-F02 (P5):** a linked `.ax` folder sends history writes and the `ax.db` check outside the project.
- **C04-A-F03 (P5):** the linked-dotfiles test does not assert that nothing was written into the linked folders.

From P04:
- **R05-F05 (P4):** `protocol.md` is created once and never refreshed.
- **R05-F07 (P4):** `created_at` has no lower bound beyond 2000, so a forged event can backdate memories.
- **R05-F08 (P4):** `operation_status` counts any memory whose id equals the operation id as committed.
- **R05-F09 (P5):** `remember_operation` parity: `''` instead of NULL for session and turn, tombstone errors, counts after a prune.
- **C01-F01 (P4):** the submitter row is written before publishing and stays on a collision, so a client can make another pending event Unauthorized.
- **C01-F02 (P4):** grants are stored at upload, so a revoked token is not re-checked at import.
- **C01-F03 (P4):** invalid JSON in `ax.json` forbids every transport, while the offline settings call the same file "defaults".
- **C01-F04 (P5):** the configuration cache keys on mtime and size.
- **C01-F05 (P5):** the MCP `ax_status` has no transports section, and `offline_submitter` rows are never pruned and have no override.

## Decisions taken in this plan (within the spec; recorded for the audit)

1. **Integrations are the existing `agents.ides`** (ADR-007 keys in `ax.json`), plus a new `agents.mode: "mcp" | "cli-only"`.
   - `ax init` records both.
   - `ax configure --integrations a,b,c` / `--mode`, and an `ax_seeding` action `integrations`, change them later.
   - A project without `agents.ides` (created before P05) keeps the surfaces it already has, plus `AGENTS.md`. No new vendor file is created until a selection is recorded.
2. **Essential vs optional.**
   - *Essential* is the ax bootstrap block or file for each selected integration, plus `AGENTS.md` (the cross-tool baseline every supported integration can read). Essential instructions cannot be unchecked while the integration is active.
   - *Optional* is the rule and skill groups. `group:` becomes a toggle (`Request.enable_groups` / `disable_groups`), and every template gets a `group:` value from a reviewed list.
   - A clean install (`--clean`) has the essential instructions and no optional rules or skills.
3. **Applicability.**
   - Only selected integrations get surfaces, and only for the recorded mode.
   - CLI-only projects get only `AX_CLI` blocks; MCP projects get only `AX_START` blocks. A block of the other family that ax wrote and nobody modified is removed on reseed.
   - Generated text names only enabled, permitted transports (P04) and features.
4. **Learned Memory.** A short Learned Memory section is generated only when `memoryProviders.providers.learned` is enabled for the project (machine decides, project restricts). It says the results are advisory hypotheses and never authoritative (ADR-004). Otherwise no Learned Memory text appears.
5. **Removal and ownership.** `managed::remove_block` removes only a block whose stamp hash matches its body. A whole ax-owned file is removed only when its content still equals what ax wrote. Anything else is kept and reported, and user text outside blocks is never touched.
   - Removal runs on IDE deselection, `ax uninit` (asked; `--keep-instructions` to skip) and `ax uninstall`.
   - Dedicated whole files get a stamp too, and drift is kept and reported, not overwritten. `--force` replaces.
6. **Vendor discovery (P05.E/H).** No vendor agent runs in this environment. Each surface in the vendor table carries its documented source and a status, `verified` or `documented-unverified`. P05.H verifies what ax controls: the files are written, found, valid and refreshable. The limitation is stated explicitly in the table and in `ax doctor`, as the acceptance criterion allows ("verified or limitation explicit").
   - Manual bootstrap per integration: `ax instructions --integration <name>` prints the exact block and where to put it.
7. **T13 signing stays in P14.A**, as the threat model assigns. P05.F bounds `KeptNewer`: a block stamped with a version above the binary's is kept but reported every time, and `--force` replaces it.
8. **The ax-admin settings page is not changed in P05.** The CLI and MCP surfaces satisfy "toggleable at init and later". The admin page follows when `ax_seeding` gains its new actions; this is recorded as an open item for P12/P15.

## Rounds

| Round | Steps | Owner files | Content |
|---|---|---|---|
| P05-R01 | A, B, C | `crates/ax-policy/src/{seeding.rs,seeding_tests.rs,config.rs}`, `crates/ax-policy/templates/**` (frontmatter only), `crates/ax-cli/src/commands/{seeding_cmd.rs,init.rs}`, `crates/ax-mcp/src/{tool_schemas.rs,tools.rs}` (`ax_seeding` only) | Decisions 1–2: the selection model with integrations, mode and group toggles; init and later changes; `group:` on every template; and the config API the other rounds read, `ax_policy::config::integrations(root) -> Integrations { ides, mode, recorded }`. Also C01-F04 (bundle and lock). |
| P05-R02 | F, G (ownership core) | `crates/ax-policy/src/instructions/managed.rs`, `crates/ax-cli/src/commands/{upgrade.rs,doctor.rs,policy.rs}` | Decisions 5 and 7, through the managed API: `remove_block`, `remove_owned_file`, whole-file stamps and refresh, `KeptNewer` reporting, CRLF (C01-F07), and the link findings (C02-A-F02, F03, F04 where feasible, C03-A-F03). Doctor gains an IDE bootstrap check with the vendor limitation; `policy sync --fix` treats files kept outside the project as kept, not failing (C03-A-F04). |
| P05-R03 | D, E | `crates/ax-policy/src/{ide_seed.rs,instructions/{workflow,sections,bootstrap,reference/**}.rs,lib.rs}`, `crates/ax-installer/src/{cli_only.rs,targets.rs}`, `crates/ax-cli/src/commands/{uninit.rs,uninstall.rs,instructions_cmd.rs}` | Decisions 1, 3, 4 and 6: surfaces driven by integrations and mode; removal on deselection, uninit and uninstall; Learned Memory gating; the vendor table with sources and statuses; `ax instructions --integration`; Cline folder parity in MCP mode. Also C01-F05, F06, C03-A-F05, C04-A-F01, F02. Runs after R01 and R02; it uses their APIs. |
| P05-R04 | P04 carry-overs | `crates/ax-offline/src/{spool.rs,validate.rs,config.rs}`, `crates/ax-usage/src/offline.rs`, `crates/ax-memory/src/offline.rs`, `crates/ax-mcp/src/tools.rs` (`operation_status`, `ax_status` only), `crates/ax-mcp/src/remote/server.rs` (tests only) | R05-F05, F07, F08, F09; C01-F01 to F05 (P04); C01-F03 (P03) gating test. Runs in parallel with R01 and R02. |
| P05-R05 | H | tests in `ax-policy`, `ax-installer`, `ax-cli` | Scenarios: selective init (only the chosen integrations' files); a clean install; group toggles at init and later; integration deselection removes unmodified ax content and keeps edits; mode switch; upgrade and reseed idempotence; Learned Memory on and off; a disabled integration; a pre-P05 project upgrade (no new vendor files); CRLF; doctor output. |
| P05-R06 | audit | — | Integration, regression and specification audit (L5 under OD-03). |
| boundary | — | — | fmt; clippy with and without intelligence (`--keep-going`); tests for ax-policy, ax-installer, ax-offline, ax-memory, ax-usage, ax-mcp and ax-cli; slim checks; default check. Needs the owner's yes. |

R01, R02 and R04 own disjoint files and run in parallel. `ax-mcp/src/tools.rs` is shared by R01 (`ax_seeding` handler) and R04 (`operation_status` and `ax_status`): each edits only its own functions, and the orchestrator resolves any conflict on cherry-pick. R03 follows R01 and R02; R05 follows R03.

## Acceptance mapping

| P05 AC | Evidence |
|---|---|
| Optional groups independently toggleable at init and later | R01 plus R05 group scenarios |
| Essential instructions retained for active integrations | Decision 2; R03; R05 clean-install scenario |
| Clean install possible | R01 `--clean`; R05 |
| Actual vendor discovery verified or limitation explicit | Decision 6; R03 vendor table; doctor; R05 |
| No duplicated files or lost user modifications | R02 ownership; R03 mode exclusivity; R05 reseed, CRLF and deselection scenarios |
| Learned Memory only instructed when enabled/permitted | Decision 4; R03; R05 |
