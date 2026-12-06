# P01.D — Seeding audit (integration)

| Field | Value |
|---|---|
| Task | P01.D (round P01-R01), master spec AX-SPEC-INTELLIGENCE-001 rev 1.0 |
| Role | Integration auditor (read-only on code) |
| Base SHA | a7a5a83ad1fc44992b040e45311fd3044090b6a3 |
| Date | 2026-12-06 |
| Mode | DEGRADED — ax MCP and `ax` CLI not available; evidence from Grep/Glob/Read only; nothing built or run |

Spec references: SPEC.md §3 "Selective seeding" (line 209), CI release invariant (line 211), P03 (lines 262-275), P05 (lines 292-304).

## Summary

ax seeds two separate layers:

1. **Bundled content.** These are optional rules and skills under `.agents/` (or `.ax/policy/`) and the machine policy. Since the 2026-12-02 selective-seeding work, one catalog, one stored selection (`ax.json` → `policy.seeding`) and a hash-based ownership lock control them. Profiles are `clean`, `recommended`, `full`, `custom` and `existing`. Init runs a picker, and the CLI, the `ax_seeding` MCP tool and the ax-admin settings page can change the selection later. This part already covers most of what P05.A-C, P05.F and the content side of P05.G ask for.
2. **IDE bootstrap.** These are the agent instruction surfaces: `AGENTS.md`, `.claude/CLAUDE.md`, `.claude/rules/ax.md`, `.cursor/rules/*.mdc`, `.continue/*`, `GEMINI.md`, `.github/copilot-instructions.md`, `.windsurfrules` and `.clinerules`. This layer counts as "core". It is **not selective**:
   - `ax init` writes **every** surface regardless of which IDEs the user chose.
   - The content is hand-written string literals for each transport, not output generated from shared capability definitions.
   - Managed blocks carry no version, and `ax uninstall` / `ax uninit` do not remove them.
   - CLI-only mode is a separate installer with its own templates and markers. In that mode `.github/copilot-instructions.md` and `.clinerules` are overwritten as whole files.

Learned-Memory gating, REST instructions, `.github/instructions/`, `.claude/skills/` and Codex-specific instruction files do not exist today. The shipped content catalog also contains several AX-repo-specific CRITICAL rules, and nothing marks them as internal.

## Seeding pipeline

### Entry points

- **`ax init`**, in `crates/ax-cli/src/commands/init.rs:113-311`, runs these steps in order:
  1. `.ax/.gitignore` (`:197`)
  2. Seeding selection via `seeding_cmd::configure_for_init` (`:200-205`). This runs the picker, uses `--clean/--profile/--select/--import`, or applies `clean` when non-interactive (`seeding_cmd.rs:158-192`; default clean at `:172-175`).
  3. `seed_default_policy` (`:206`), which is now just `seeding::reconcile` (`seed.rs:364-373`)
  4. The `.agents` directory prompt (`:207`)
  5. `seed_project_cursor_skills` (`:210-213`), which links `.cursor/skills/<n>` to `.agents/skills/<n>` (`seed.rs:787-801`)
  6. `seed_global_policy` (`:214`), which runs the machine-scope reconcile (`seed.rs:754-771`)
  7. The stack picker (`:215-230`)
  8. The IDE picker, which writes MCP config only (`:231`, `apply_ide_choice` `:872-919`)
  9. Command Center config (`:241-244`)
  10. **IDE bootstrap** `ax_policy::seed_ide_agent_workflow(&root)` (`:245`), which is unconditional
  11. `sync_instructions(.., fix=true)` (`:246-249`)
- **`ax install`**: `crates/ax-cli/src/commands/install.rs:15-31` leads to `installer::run_installer` (`crates/ax-cli/src/installer/mod.rs`).
  1. It seeds the machine policy and global Cursor skills and stores skills in `~/.ax/global.db`.
  2. It then calls either `ax_installer::install_cli_only` (`--mode cli-only`, `mod.rs:~68`) or the MCP target installer (`crates/ax-installer/src/targets.rs:84-110, 188, 320-343`).
  3. The MCP target installer writes **MCP config only**. It writes no instruction files.
- **`ax upgrade`**: `refresh_ide_files_once_per_version` (`crates/ax-cli/src/commands/upgrade.rs:35-51`) re-runs `seed_ide_agent_workflow` once per binary version. The binary version is stamped in `.ax/ide-seed-version` (`:22`).
- **`ax bootstrap`**: writes the architecture seed (Pi/Ax rules and skills, `AX_SEED_VERSION = "2.0.0"`, `crates/ax-policy/src/bootstrap.rs:14, 165`, ids `:1500-1638`). These now appear in the seeding catalog as `Origin::ArchitectureSeed` (`seeding.rs:240-258`).

### Template storage

All templates are embedded at compile time with `include_str!` or `concat!`:

- **Content catalog:** `crates/ax-policy/src/seed.rs:14-115` (`TEMPLATES`) reads from `crates/ax-policy/templates/{rules,skills}/`. It also includes skill bundles and the bootstrap manifest. Stack packs live in `templates/stacks`, and `templates/packs/azdo-fullstack` is also present.
- **MCP-mode IDE bootstrap:** `crates/ax-policy/src/ide_seed.rs:46-135`. Templates `templates/ide/{claude,cline,continue,cursor}/`. The `CLAUDE_INSTRUCTIONS_BLOCK` and `AGENTS_INSTRUCTIONS_BLOCK` are Rust string literals (`:62-130`). The Gemini, Copilot and Windsurf blocks are aliases of `AGENTS_INSTRUCTIONS_BLOCK` (`:132-134`).
- **CLI-only bootstrap:** `crates/ax-installer/src/templates/cli_only_*.md` (`cli_only.rs:10-19`).
- **Offline protocol:** `crates/ax-offline/templates/protocol.md` plus JSON schemas (`crates/ax-offline/src/spool.rs:24, 261-266`).
- **MCP server instructions:** a separate hand-written builder, `crates/ax-mcp/src/tools.rs:5402` (`server_instructions`).

## Vendor target matrix

### MCP mode (`ax init` / `ax upgrade` → `seed_ide_agent_workflow_with_force`, `ide_seed.rs:674-691`)

| Surface written | Ownership | Ref | Written when |
|---|---|---|---|
| `.cursor/rules/ax.mdc` | whole file, refreshed on drift | `ide_seed.rs:375-382` | always, unless another `.cursor/rules/*.mdc` already carries the bootstrap |
| `.cursor/rules/mcp-callmcp-shape.mdc` | whole file | `:383-390` | always |
| `.continue/rules/ax.md` | whole file | `:391-398` | always |
| `.continue/mcpServers/ax.json` (**MCP config**) | whole file, kept if edited unless `--force` | `:399-408` | always |
| `.claude/rules/ax.md` | whole file | `:409-416` | always |
| `.claude/CLAUDE.md` | `<!-- AX_START -->…<!-- AX_END -->` block | `:427-440` | always |
| `AGENTS.md` | marked block | `:442-451` | always |
| `GEMINI.md` | marked block | `:453-462` | always |
| `.github/copilot-instructions.md` | marked block | `:464-473` | always |
| `.windsurfrules` | marked block | `:475-484` | always |
| `.clinerules` (file form) | whole file when new, marked block when existing; a `.clinerules/` directory is skipped | `:519-553` | always |
| `.cursor/skills/<n>` → `.agents/skills/<n>` | symlink or copy of enabled skills | `seed.rs:787-801`, `seeding.rs:594,1749` | when skills are enabled |
| Legacy `.cursor/rules/ax-agent-workflow.mdc` | removed | `:253-261` | always |

The doc comment at `ide_seed.rs:660-663` states that ax "Seeds **all** agent surfaces … so a teammate on a different IDE still gets `ax_preflight`".

**MCP config written per IDE target** (`targets.rs:223-235`, installed in `install_target` `:320-343`):

| Target | MCP config file |
|---|---|
| claude | `~/.claude.json`, `<proj>/.mcp.json` |
| cursor | `~/.cursor/mcp.json` |
| codex | `~/.codex/config.toml` |
| opencode, hermes | own config paths |
| gemini | `~/.gemini/settings.json` |
| kiro | `~/.kiro/settings/mcp.json` |
| vscode | project `.vscode/mcp.json` (UNVERIFIED exact path; `vscode_mcp_path`) |
| windsurf, zed | user config |
| continue | project and global `mcpServers` |
| jetbrains | plugin |
| antigravity | own config |

Instruction surfaces are **not** tied to this target list.

**Not written in either mode:**
- `.github/instructions/*.instructions.md`
- `.claude/skills/`
- root `CLAUDE.md` (only `.claude/CLAUDE.md` is written)
- `.codex/*` instruction files (Codex relies on `AGENTS.md`)
- Kiro steering (`.kiro/steering`)
- `.roo/`
- Zed `.rules`
- JetBrains/Junie guidelines

The Grep for `.github/instructions`, `.codex`, `.kiro`, `.roo` and `.junie` in `crates/ax-policy/src`, `crates/ax-installer/src` and `crates/ax-cli/src/commands` returned no writers.

### CLI-only mode (`ax install --mode cli-only`, `crates/ax-installer/src/cli_only.rs:111-281`)

Default targets are vscode, cursor, windsurf, continue, claude, gemini and cline (`:98-100`). Zed, jetbrains, kiro, codex, hermes and opencode get only the shared files (`:103`).

| Target | Files | Write mode |
|---|---|---|
| vscode/copilot | `.github/copilot-instructions.md`, `.github/skills/ax-cli/SKILL.md` | **whole-file overwrite** (`write_file`, `:173-185`) |
| cursor | `.cursor/rules/ax-cli.mdc` and `~/.cursor/hooks.json` | overwrite and hook merge |
| windsurf | `.windsurfrules` | `<!-- AX_CLI_START -->` block (`:206`) |
| continue | `.continue/rules/ax-cli.md` | overwrite. No MCP file is written. |
| claude | `.claude/rules/ax-cli.md` (overwrite), `~/.claude/settings.json` hooks, `.claude/CLAUDE.md` (`AX_CLI` block) | mixed |
| gemini | `GEMINI.md` | `AX_CLI` block |
| cline/antigravity | `.clinerules` | **whole-file overwrite** (`:247`) |
| shared (always) | `.agents/skills/ax-cli/SKILL.md` (overwrite), `AGENTS.md` (`AX_CLI` block) | `:263-281` |

No MCP config is written in this mode. However, a later `ax init` or `ax upgrade` still writes the full MCP-mode bootstrap (`init.rs:245`, `upgrade.rs:47`), because `ide_seed.rs` has no notion of cli-only.

## Managed sections, versioning and preservation

- **Markers.**
  - The MCP bootstrap uses `<!-- AX_START -->` / `<!-- AX_END -->` (`ide_seed.rs:46-47`). `replace_or_append_marked_section` (`:166-206`) replaces only the block and keeps text outside it. Reversed markers cause an append.
  - CLI-only uses separate markers, `<!-- AX_CLI_START -->` / `<!-- AX_CLI_END -->` (`cli_only.rs:20-21`). Its `managed_block_range` (`:304-310`) is more robust: it pairs the nearest START.
  - The two marker families can coexist in one file.
- **Versioning of the IDE bootstrap.**
  - The marked blocks have **no version field**. Drift is detected by exact or trimmed comparison with the embedded template (`:189, 297-303`).
  - Any difference inside the block is overwritten, so user edits inside the block are lost by design.
  - Refresh is gated by the per-binary stamp `.ax/ide-seed-version` (`upgrade.rs:22, 35-51`).
  - Dedicated whole files are refreshed on drift (`OnDrift::Refresh`). Only `.continue/mcpServers/ax.json` is kept when edited (`:305-313, 343-346`).
- **Intentional removal.** `history::leave_absent` / `note_written` (`ide_seed.rs:555-658`) record which IDE files ax wrote. A file the user deleted is not recreated unless `--force` is given. An `AGENTS.md` written by hand does not count as an ax install (`:609-616`).
- **Content catalog (rules and skills).**
  - **Versioning:** the `seedVersion` frontmatter (`seeding.rs:341`, default "1").
  - **Ownership lock:** `.ax/…/seeding.lock.json` holds a per-file content hash (`seeding.rs:27, 738-770, 1652+`).
  - **Upgrade:** a file is rewritten only when its hash equals the one ax recorded (`upgrade_files`, `:1563-1593`).
  - **Disable:** a file ax still owns is deleted. A user-modified file is moved to the inactive root with `enabled: false` and is never overwritten; older copies are timestamped (`ensure_inactive`, `:1595-1650`). Cursor skill mirrors follow the same rule (`remove_mirror`, `:1700-1740`).
  - **New components:** a component added by a newer ax stays off unless `autoEnableNew` is set (`:454-456`).
- **Repair and verification.**
  - `verify_ide_bootstrap` (`ide_seed.rs:919-972`) and `sync_ide_bootstrap_with_force` (`:994+`) check and repair the IDE files.
  - `sync_instructions` (`seed.rs:925-990`) checks and repairs the `MANAGED` protocol files, and only when they are enabled in the selection (`:941-946`).
  - `verify_cli_only` (`cli_only.rs:47`) is surfaced by `ax doctor` (`doctor.rs:221-244`).
- **Uninstall and cleanup.**
  - `ax uninstall` (`installer/mod.rs:111-115` → `targets.rs:353-378`) removes MCP config, hooks and panels only.
  - `ax uninit` (`crates/ax-cli/src/commands/uninit.rs:19-27`) removes git hooks and `.ax/`.
  - Nothing removes the AX_START or AX_CLI blocks, `.cursor/rules/ax*.mdc`, `.claude/rules/ax*.md`, `.continue/rules/ax*.md` or `.agents/skills/ax-cli`.
  - Per-IDE deselection during init (`init.rs:880-898`) likewise removes MCP config only.

## Selective seeding status

| Requirement (SPEC §3 / P05) | Status at base SHA | Evidence |
|---|---|---|
| Optional rule/skill checkboxes at init | **Present** (picker, profiles, `--select`, `--import`; clean when non-interactive) | `seeding_cmd.rs:24-44, 158-192`; `init.rs:200-205` |
| Change after init (CLI/MCP/admin) | **Present** | `seeding_cmd.rs` (`ax skills`/`ax rules`/`ax configure`); `ax_seeding` MCP tool `crates/ax-mcp/src/tool_schemas.rs:274`; `crates/ax-admin/web-ui/src/pages/settingsSeeding.tsx`, `seedingModel.ts` |
| Clean install without optional rules/skills | **Present** (`Profile::Clean`; `STARTUP_CORE_NOTICE` replaces the startup skill) | `seeding.rs:985-1060, 1879-1895` |
| Group selection | **Partial.** A `group:` frontmatter key becomes `category` (`seeding.rs:342`), but only 5 templates set it (agent-orchestration ×2, session-protocol, supply-chain, tooling) | Grep `^group:` in `crates/ax-policy/templates` |
| Essential vs optional | **Essential:** IDE bootstrap (all surfaces), MCP server instructions, `STARTUP_CORE_NOTICE`. **Optional:** every bundled rule and skill. `RECOMMENDED` is a fixed list of 14 keys | `seeding.rs:1-13, 33-49`; `docs/specs/selective-seeding/SPEC.md` "Principle" |
| Integrations / interface instructions selectable | **Absent.** The IDE picker controls MCP config only, and instruction surfaces are written for all vendors | `init.rs:231, 245`; `ide_seed.rs:660-691` |
| Learned Memory instructions only when enabled | **Absent.** `MEMORY_PROCEDURE_SENTENCE` is hard-coded into every block and verified as mandatory | `ide_seed.rs:19-28, 69, 109, 717-719` |
| Stale-instruction removal on disable | Rules/skills: **present**. IDE bootstrap: **absent** | see the managed-sections section above |

## Generation source

- The instructions are **hand-written for each transport**. There is no capability registry from which instructions are generated.
- The only shared fragments are Rust macros and constants:
  - `memory_procedure!` and `offline_procedure!` (`ide_seed.rs:21-40`)
  - `CONVERSATION_CACHE_SENTENCE`, `WORKING_CONTEXT_SENTENCE` and `SESSION_ID_SENTENCE` (`:10-17`), which tests assert are also present in MCP `server_instructions` (`tools.rs:7381`)
- **MCP vs CLI divergence:**
  - The MCP blocks (`ide_seed.rs:62-130`) include a CLI fallback paragraph and say "Mode: CLI".
  - The CLI-only templates (`crates/ax-installer/src/templates/`) are separate files with their own memory sentence, `MEMORY_PROCEDURE_CLI_SENTENCE` (`cli_only.rs:24`).
  - MCP `server_instructions` (`tools.rs:5402+`) is a third hand-written text. It still teaches the old memory wording ("store it with ax_remember… Relevant memories are auto-injected"), without the trigger/cue procedure.
- No REST instructions exist anywhere.
- The tool reference in `AGENTS_INSTRUCTIONS_BLOCK` (`:120`) is a static list, not derived from `tool_schemas.rs`.
- The `AGENTS.md` block names the server "`user-ax`" (`ide_seed.rs:94`). That is Cursor's display naming; other clients register it as `ax`.

## Internal vs shipped governance

- **This repo's governance.** `/home/user/ax/.agents/rules/` holds 60 rules, for example:
  - `slim-ax-only`, `rebuild-headless-and-admin-after-feature`, `always-commit-and-push-finished-work`, `ide-parity`, `cli-mcp-parity-ide-rules`, `test-admin-fixed-port` and `no-per-version-updates`, which are not in the shipped catalog
  - many stack rules (rust-*, go-*, python-*, and others)
- **Shipped catalog.** The project catalog (`seed.rs:14-115` plus bundles and the architecture seed) includes several rules that are **AX-repository-specific CRITICAL rules**. Their globs and triggers point at AX's own paths:
  - `web-ui-rebuild` (globs `crates/ax-web/web-ui/**`)
  - `release-all-platforms` (globs `site/public/releases/**`, `.github/workflows/release.yml`)
  - `install-version-resolution` (globs `install.ps1`, `crates/ax-cli/src/version_check.rs`)
  - `codegraph-parity` (`EXTRACTION_VERSION`)
  - `docs-with-features` (CRITICAL, alwaysApply)
  - `dutch-pr-comments` (CRITICAL, alwaysApply)
  - `old-coder-mandatory`

  They are excluded from `clean` and `recommended` but are enabled by the `full` profile (`seeding.rs:1050`).
- **Missing mechanism.** No flag (`internal`, `scope: ax-repo`) or build-time filter keeps AX-internal governance out of customer seeds. The RECOMMENDED allow-list (`seeding.rs:31-49`) is the only guard.
- **Architecture seed.** The Pi/Ax rules from `bootstrap.rs` (4 CRITICAL alwaysApply per `docs/specs/selective-seeding/SPEC.md` S4) are also offered to customers.
- **P03.F conflict.** P03.F asks for "AX repository governance (phase rules, rebase, Pink Gate paused)" in *applicable* managed instructions. No applicability selector exists today to keep that governance limited to the AX repo.

## Offline protocol seeding

- `.ax/offline/protocol.md`, `schemas/*.json` and `manifest.json` are written by `ax_offline::Spool::init` (`crates/ax-offline/src/spool.rs:235-295`). Files are create-only (`write_new`) and existing files are kept. `manifest.json` gets a `project_id` when one is known (`:275-293`).
- Callers:
  - the sync/import path in `crates/ax-usage/src/offline.rs:490-497`, when `.ax/` exists and the spool does not, and `:655-656` for MCP/REST submission
  - `crates/ax-memory/src/offline.rs:1075`, lazily when pending work exists
- `ax init` does not call it directly (Grep of `init.rs` shows no offline call), so the spool appears on the first sync. The exact CLI trigger is UNVERIFIED.
- `ops.rs:634-639` flags an old `protocol.md` but keeps it, so the offline guide is not upgraded.
- The agent-facing procedure lives in the IDE blocks (`ide_seed.rs:33-40`) and is verified by `crates/ax-policy/tests/offline_procedure.rs`.

## Tests

| Suite | Count | Covers |
|---|---|---|
| `crates/ax-policy/src/ide_seed.rs` (mod tests `:1022+`) | 36 | block replace/append, keeping user text (`:1590, 1763`), stale-block refresh, verify, removal history |
| `crates/ax-policy/src/seeding_tests.rs` | 37 | catalog, profiles, plan/apply, lock, preservation |
| `crates/ax-policy/src/seed.rs` | 42 | templates, `MANAGED` sync |
| `crates/ax-policy/tests/offline_procedure.rs`, `freshness.rs` | — | offline sentence on surfaces; freshness |
| `crates/ax-installer/src/cli_only.rs` (`:351-600`) | 16 | all CLI surfaces, no MCP file in CLI mode, memory sentence, marker robustness |
| `crates/ax-cli/src/commands/upgrade.rs` | 19 | includes the stale AX block refresh (`:1224`) |
| `crates/ax-cli/tests/seeding_cli.rs` | 7 | — |
| `crates/ax-cli/tests/init_ides.rs` | 7 | — |
| `crates/ax-cli/tests/init_all.rs` | 2 | — |
| `crates/ax-cli/tests/uninit_confirm.rs` | 3 | — |
| `crates/ax-admin/web-ui/src/seedingModel.test.ts` | — | — |
| `docs/specs/selective-seeding/bench.py`, `cross.py` | — | — |

Missing tests:
- real vendor discovery (an agent actually loading the file)
- IDE-selective instruction generation
- uninstall/uninit cleanup of instruction files
- CLI-only overwrite of a user-authored `.clinerules` or `copilot-instructions.md`
- generated-vs-implemented capability parity (CI release invariant)

## Findings

| ID | Path | Description | Sev | Conf | Blocking? |
|---|---|---|---|---|---|
| P01-F301 | `crates/ax-policy/src/ide_seed.rs:660-691`; `crates/ax-cli/src/commands/init.rs:231,245` | `ax init` and `ax upgrade` write instruction files for **all** vendors (AGENTS, CLAUDE, GEMINI, Copilot, Windsurf, Cline, Cursor, Continue) whatever the IDE selection. This contradicts §3 "Do not generate every location indiscriminately" and P05.D/E. The IDE picker controls only MCP config. | P2 | High | Yes for P05 |
| P01-F302 | `crates/ax-installer/src/cli_only.rs:173-177, 247, 282-299` | CLI-only install overwrites `.github/copilot-instructions.md` and `.clinerules` as whole files (`write_file`), destroying user-authored content. The same install uses marked blocks for AGENTS, CLAUDE, GEMINI and Windsurf. This violates "preserve user-owned modifications". | P1 | High | Yes for P05.F |
| P01-F303 | `crates/ax-cli/src/installer/mod.rs:111-115`; `crates/ax-installer/src/targets.rs:353-378`; `crates/ax-cli/src/commands/uninit.rs:19-27`; `init.rs:880-898` | No path removes AX-managed instruction artifacts: the AX_START/AX_CLI blocks, `ax*.mdc`/`ax*.md` rule files, `.agents/skills/ax-cli`, `.continue/mcpServers/ax.json`. Uninstall, uninit and IDE deselection remove MCP config and hooks only. Required by §3 "safely remove only AX-managed artifacts" and P16.F. | P2 | High | Yes for P05.D/P16.F |
| P01-F304 | `crates/ax-policy/src/ide_seed.rs:46-47,166-206`; `cli_only.rs:20-21` | Managed IDE blocks carry no version or ownership hash. Any in-block difference is overwritten, and versioning is a per-binary stamp (`upgrade.rs:22`). There are also two independent marker families (MCP and CLI) and nothing to reconcile them. P05.F asks for versioned sections and conflict handling. | P3 | High | No (design input for P05.F) |
| P01-F305 | `crates/ax-policy/src/ide_seed.rs:62-135`; `crates/ax-installer/src/templates/*`; `crates/ax-mcp/src/tools.rs:5402` | Instructions are hand-written in three places (MCP IDE blocks, CLI-only templates, MCP server_instructions), with only a few shared sentences. There is no authoritative capability definition (P03.A-D) and no REST instructions (P03.E). This blocks the CI release invariant. | P2 | High | Yes for P03 |
| P01-F306 | `crates/ax-mcp/src/tools.rs:5402+` vs `ide_seed.rs:19-28` | MCP server_instructions teach an older memory procedure ("store it with ax_remember … auto-injected"), not the trigger/cue/archive/confirm procedure in the seeded blocks. The two surfaces have drifted apart. | P3 | Medium | No |
| P01-F307 | `crates/ax-policy/src/ide_seed.rs:19-28,69,109,717-719` | The Learned Memory procedure is unconditionally embedded and verified as mandatory. There is no enable/permit gating, which is required by §3 and the P05 acceptance criteria. | P2 | High | Yes for P05.D |
| P01-F308 | `crates/ax-policy/src/seed.rs:14-115`; `crates/ax-policy/templates/rules/{web-ui-rebuild,release-all-platforms,install-version-resolution,codegraph-parity,docs-with-features,dutch-pr-comments,old-coder-mandatory}.mdc` | AX-repo-specific CRITICAL rules (globs on `crates/ax-web/web-ui/**`, `site/public/releases/**`, `install.ps1`, and others) ship in the customer catalog and are enabled by `--profile full`. Nothing separates internal governance from customer seeds, and P03.F would add more AX governance. | P2 | High | Yes for P03.F/P05 |
| P01-F309 | `crates/ax-cli/src/commands/init.rs:245`; `upgrade.rs:47`; `ide_seed.rs` | CLI-only mode is not persisted or respected: a later `ax init` or `ax upgrade` writes the MCP-mode bootstrap next to the CLI-only blocks. Agents in a CLI-only project then get both "call `ax_preflight` (MCP)" and "use the CLI exclusively". | P2 | Medium | Yes for P05.D |
| P01-F310 | Vendor matrix above | `.github/instructions/`, `.claude/skills/`, Codex-specific files, Kiro steering, Zed/JetBrains instruction surfaces and root `CLAUDE.md` are not written. Codex, zed, jetbrains, kiro, hermes and opencode rely only on `AGENTS.md`. There is no explicit manual-bootstrap documentation per integration (P05.G) and no verification that each vendor actually discovers the files (P05.H). | P3 | Medium | No (P05 scope) |
| P01-F311 | `crates/ax-policy/src/ide_seed.rs:94` | The AGENTS/GEMINI/Copilot/Windsurf block names the MCP server "`user-ax`" (Cursor naming). Clients configured by `targets.rs` register it as `ax`, so the instruction may mislead. | P4 | Medium | No |
| P01-F312 | `crates/ax-policy/templates` (`group:` frontmatter) | Group selection exists, but only 5 templates declare `group:`. All others fall back to `general`, so group checkboxes are not meaningful yet (P05.A). | P4 | High | No |
| P01-F313 | `/home/user/ax/.claude/CLAUDE.md` vs `ide_seed.rs:80-82` | This repo's own checked-in `.claude/CLAUDE.md` block is older than the template: it says "Mode: DEGRADED" on MCP failure and lacks the `ax tool` line, while the template says "Mode: CLI". The repo does not dogfood its current seed. | P4 | High | No |
| P01-F314 | `crates/ax-offline/src/ops.rs:634-639`; `spool.rs:261-273` | `.ax/offline/protocol.md` is create-only. An outdated guide is reported but never upgraded, and there is no ownership hash, so offline guidance can go stale across versions. | P4 | Medium | No |

## Unverified

- Exact `vscode_mcp_path`, `windsurf_mcp_path`, `zed_settings_path`, opencode, hermes and antigravity config paths (functions referenced at `targets.rs:226-233`, bodies not read).
- The ax-admin Rust routes behind `settingsSeeding.tsx` (only the web-ui files were located). The actual payload of the `ax_seeding` MCP tool (only its schema name at `tool_schemas.rs:274`).
- The contents of the 7 `seeding_cli.rs` / 7 `init_ides.rs` tests (counted, not read).
- Whether any CLI command (for example `ax offline init`) creates the offline spool explicitly. Only the lazy callers were found.
- Whether Claude Code, Codex, Copilot, Cline and others actually load each seeded path. Nothing was run, as required by DEGRADED mode and the no-build constraint.
- The exact `seeding.lock.json` location (constant at `seeding.rs:27`; directory resolution not traced).
