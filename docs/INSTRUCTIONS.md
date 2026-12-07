# Agent instructions

ax tells each agent how to reach it through instruction surfaces: an ax block in a file you share with ax (`AGENTS.md`, `.claude/CLAUDE.md`, `GEMINI.md`, ...) or a whole file ax owns (`.cursor/rules/ax.mdc`, ...). Which surfaces a project gets follows two settings in `ax.json`:

- `agents.ides`: the integrations you selected (`claude`, `cursor`, `codex`, ...).
- `agents.mode`: how agents reach ax, `mcp` (the default) or `cli-only`.

`ax init`, `ax policy sync --fix` and the refresh after `ax upgrade` write the surfaces of the selected integrations in the project's mode: the MCP-mode ones, or, once the project is CLI-only (`ax install --mode cli-only` records that in a folder that is already an ax project, one with `.ax/` or `ax.json`, as do `ax init --mode cli-only` and `ax configure --mode cli-only`), the CLI-only ones. `ax init` keeps a CLI-only project CLI-only unless you pass `--mode mcp`, and records no mode you did not choose. Once the mode `cli-only` is recorded, the same commands also remove ax's server entry from the project's own MCP configs (`.mcp.json`, `.vscode/mcp.json`, `.continue/mcpServers/ax.json`); the MCP configs in your home folder serve every project and stay (`ax uninstall` removes ax from them). `AGENTS.md` is the baseline every integration reads. A surface of an integration you no longer select, or of the other mode, loses its ax content, but only while nobody edited it (see [Ownership](#ownership)).

## Choose integrations and mode: `ax configure`

```bash
# Record the integrations (comma-separated ids, or `none`)
ax configure --integrations claude,cursor

# Record the mode: mcp or cli-only
ax configure --mode cli-only

# Both at once; show the plan only
ax configure --integrations cursor --mode mcp --dry-run
```

`--integrations` and `--mode` apply to a project, not to `--machine`. An unknown integration id is refused with the list of valid ids. When only these flags are given, the skills and rules stay as they are. Given together with other changes, they are recorded only when the whole command passes its checks (nothing is recorded on a dry run, a refused group or id, or a declined plan), and `--json` prints one document with `integrations` and `integrationsApplied`. Afterwards run `ax policy sync --fix` to bring the instruction surfaces in line with the new selection, in either mode.

`cline` is an instruction-only integration: ax records it and writes its `.clinerules` surfaces, but has no MCP target for it, so `ax install` skips it with a note and you configure the ax MCP server in Cline by hand.

Upgrading a project that recorded `antigravity` to get the Cline rules: `antigravity` no longer selects `.clinerules`. While `antigravity` is recorded, `cline` is not, and `.clinerules` still holds ax's unmodified block, ax keeps refreshing it as if `cline` were recorded and tells you once to record it: `ax configure --integrations <your list>,cline`.

The same command switches groups of bundled skills and rules on or off:

```bash
# Enable every item of these groups, and what they need
ax configure --enable-group code-review,release

# Switch every item of a group off
ax configure --disable-group deploy-ops
```

`ax configure` lists the available groups. Add `--cascade` to also switch off what needs a disabled item, and `--yes` to apply without asking.

## Print the text for one integration: `ax instructions --integration`

To set an agent up by hand, or to see exactly what ax writes, print the surfaces of one integration:

```bash
ax instructions --integration cursor
ax instructions --integration claude --mode cli-only
ax instructions --integration cline --json
```

For each surface it prints the path, how ax writes it (`block`, `file` or `json`), where the vendor documents the location, its status, and the exact text. A block goes into the file as printed, markers and stamp line included, so a later `ax policy sync --fix` refreshes it. Without `--mode` the project's recorded mode is used, else `mcp`. The texts follow the project in the current directory (its Learned Memory setting and, in MCP mode, its audiences).

An unknown integration or mode exits with status 9 (invalid argument) and names the valid values. Without `--integration`, `ax instructions` prints the full reference (`--transport mcp|cli|rest|all`).

## Remove the instructions: `ax uninit`

`ax uninit` removes ax's instruction content before it deletes `.ax/`:

- On a terminal without `--yes`, ax asks once whether to remove the instructions.
- With `--yes`, or without a terminal, it removes them.
- `--keep-instructions` leaves every block and file in place.

Either way only unmodified ax content goes: ax blocks are cut from shared files (your own text stays; a file that held nothing else is deleted when ax created it), and whole files ax owns are deleted. Every surface ax kept is listed with the reason: edited, written by a newer ax, a link, or outside the project. Delete those by hand if you no longer want them.

## Remove the instructions: `ax uninstall`

`ax uninstall` removes ax from the agent MCP configurations and then removes the agent instructions of the project in the current directory the same way `ax uninit` does: only unmodified ax content goes, and every surface it kept is listed with the reason. `ax uninstall --keep-instructions` leaves every instruction block and file in place.

## Ownership

ax stamps every block and whole file it writes with the instructions version and a fingerprint of its text. ax refreshes or removes a surface only while the stamp matches its content, or while the content equals a text an earlier ax release wrote. A surface you edited, a newer ax wrote, a link, or a path that leads outside the project is kept and reported; `ax policy sync --fix --force-ide` replaces edited ax blocks.

Limitations in CLI-only mode: `--force-ide` does not replace an edited CLI-only block or file (`ax policy sync --fix --force` does), and `ax policy pack import` and the MCP policy tools remove the MCP-mode text but do not write the CLI-only text; run `ax policy sync --fix` afterwards.

## Learned Memory

When the learned memory provider is enabled (`memoryProviders.providers.learned` in `~/.ax/config.json`), the seeded instructions carry a Learned Memory section: its results are advisory hypotheses that an agent checks against the code graph, the approved spec or a stored memory before acting on them. Without the provider the section is left out. The section mentions training (`ax learned-memory hardware`, `train`, `evaluate`, `feasibility`) only where training is enabled: learned memory on, `learnedMemory.training.enabled: true` and a trainer command in `~/.ax/config.json`, and no `learnedMemory.training.enabled: false` in the project's `ax.json`. Elsewhere it carries no training text.

The operations in the section are generated from the action table of `ax_learned_memory` in the capability registry (`ax_capability::actions::LEARNED_MEMORY_ACTIONS`): each action with its remote grant, and its CLI command in the CLI-only variant, which names no MCP action, tool or route. The deferred operations (`ax_capability::DEFERRED_OPERATIONS`: models list, activate and rollback, query, benchmark, enable, disable) are named with the step they are deferred to and the reason, and the unsupported operation `doctor` (`ax_capability::UNSUPPORTED_OPERATIONS`, not planned) with its reason; every transport answers them with `unsupported` (CLI exit 3, HTTP 501). Over REST the tool is called through the generic route `POST|GET /v1/projects/{project}/tools/ax_learned_memory` (see [REST](REST.md)).

## Discovery and REST

The compact bootstrap, the MCP and CLI references and the REST reference name the discovery capability on each transport: `ax_capabilities` (MCP), `ax capabilities --json` (CLI) and `GET /v1/projects/{project}/capabilities` (REST). It reports what the caller may call, each operation's state and the resolved transport order; it does not switch transports, the agent does. The REST reference (`ax instructions --transport rest`) is generated from the registry: the generic tool route, the capabilities route, `GET /v1/openapi.json`, `Idempotency-Key`, the session argument names and the status table of the error taxonomy. [REST](REST.md) explains it.

The instructions version in the managed-block stamp is 2 from P12-R05 on: `ax policy sync --fix` refreshes an unmodified block an earlier ax wrote.

## Vendor table

Every surface ax writes, which integration selects it, in which mode, and where the vendor documents that its agent reads it. No vendor agent runs where ax is tested, so every row is `documented-unverified`.

<!-- vendor-table: generated from ax_policy::instructions::reference::vendors::markdown_table() -->
| Path | Integrations | Mode | Kind | Documented source | Status | Note |
|---|---|---|---|---|---|---|
| `AGENTS.md` | all (baseline) | mcp | block | https://agents.md | documented-unverified | baseline for every integration |
| `.claude/CLAUDE.md` | claude | mcp | block | https://docs.anthropic.com/en/docs/claude-code/memory | documented-unverified |  |
| `.claude/rules/ax.md` | claude | mcp | file | repo docs | documented-unverified | named by the .claude/CLAUDE.md block |
| `.cursor/rules/ax.mdc` | cursor | mcp | file | https://docs.cursor.com/context/rules | documented-unverified |  |
| `.cursor/rules/mcp-callmcp-shape.mdc` | cursor | mcp | file | https://docs.cursor.com/context/rules | documented-unverified |  |
| `.continue/rules/ax.md` | continue | mcp | file | https://docs.continue.dev/customize/deep-dives/rules | documented-unverified |  |
| `.continue/mcpServers/ax.json` | continue | mcp | json | https://docs.continue.dev/customize/deep-dives/mcp | documented-unverified | project MCP server entry |
| `GEMINI.md` | gemini | mcp | block | https://github.com/google-gemini/gemini-cli | documented-unverified |  |
| `.github/copilot-instructions.md` | vscode, copilot | mcp | block | https://docs.github.com/en/copilot/customizing-copilot/adding-repository-custom-instructions-for-github-copilot | documented-unverified |  |
| `.windsurfrules` | windsurf | mcp | block | https://docs.windsurf.com/windsurf/cascade/memories | documented-unverified |  |
| `.clinerules` | cline | mcp | block | https://docs.cline.bot/features/cline-rules | documented-unverified | when .clinerules is a file; no Cline MCP target (configure the ax server in Cline by hand) |
| `.clinerules/ax.md` | cline | mcp | block | https://docs.cline.bot/features/cline-rules | documented-unverified | when .clinerules is a folder of rule files |
| `AGENTS.md` | all (baseline) | cli-only | block | https://agents.md | documented-unverified | baseline for every integration |
| `.agents/skills/ax-cli/SKILL.md` | all (baseline) | cli-only | file | repo docs | documented-unverified | the shared CLI skill |
| `.claude/CLAUDE.md` | claude | cli-only | block | https://docs.anthropic.com/en/docs/claude-code/memory | documented-unverified |  |
| `.claude/rules/ax-cli.md` | claude | cli-only | file | repo docs | documented-unverified |  |
| `.cursor/rules/ax-cli.mdc` | cursor | cli-only | file | https://docs.cursor.com/context/rules | documented-unverified |  |
| `.continue/rules/ax-cli.md` | continue | cli-only | file | https://docs.continue.dev/customize/deep-dives/rules | documented-unverified |  |
| `GEMINI.md` | gemini | cli-only | block | https://github.com/google-gemini/gemini-cli | documented-unverified |  |
| `.github/copilot-instructions.md` | vscode, copilot | cli-only | block | https://docs.github.com/en/copilot/customizing-copilot/adding-repository-custom-instructions-for-github-copilot | documented-unverified |  |
| `.github/skills/ax-cli/SKILL.md` | vscode, copilot | cli-only | file | repo docs | documented-unverified |  |
| `.windsurfrules` | windsurf | cli-only | block | https://docs.windsurf.com/windsurf/cascade/memories | documented-unverified |  |
| `.clinerules` | cline | cli-only | block | https://docs.cline.bot/features/cline-rules | documented-unverified | when .clinerules is a file |
| `.clinerules/ax-cli.md` | cline | cli-only | block | https://docs.cline.bot/features/cline-rules | documented-unverified | when .clinerules is a folder of rule files |

Integrations that read only the baseline (`AGENTS.md`, and in CLI-only mode the shared skill): codex, opencode, hermes, antigravity, kiro, zed, jetbrains.

Limitation: vendor discovery is documented, not verified by ax. ax checks that its files are written, inside the project, valid and refreshable; that a vendor's agent loads them is taken from the source above. Print the exact text and location for one integration with `ax instructions --integration <name>`.

<!-- /vendor-table -->
