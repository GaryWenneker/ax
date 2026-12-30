---
title: CLI
description: Reference for ax commands, arguments, and flags in the current main source.
---

Run `ax <command> --help` for the same information from the installed binary. Global help: `ax --help`.

The MCP server (`ax serve --mcp`) is started by your agent — you do not run it manually. See [MCP Server](/reference/mcp-server/).

This page describes the CLI of the headless ax: the CLI and the MCP server, without a built-in interface. The visual interface comes with it: run [`ax admin`](#ax-admin).

## Which build has which command

![install-slim.sh --version: one specific build](/screenshots/cli-installer-pinned.png)

There are two builds of `ax`. Headless ax has the CLI and the MCP server. The full ax added the Command Center, the desktop client and self-update. The full ax is no longer released; see [Headless ax and ax-admin](/guides/phase-out/). Headless ax is released for Linux, macOS, Windows and WSL2 ([Headless ax](/guides/headless-ax/)); the CLI and MCP server of the full ax are the same commands.

Every command on this page is in headless ax, except these:

| Command | In headless ax |
|---|---|
| [`ax web`](#ax-web-path) | Exits with a message that it is not part of this build |
| [`ax share`](#ax-share-path) | Exits with a message that it is not part of this build |
| [`ax desktop`](#ax-desktop-path) | Exits with a message that it is not part of this build |
| [`ax ship --watch`](#ax-ship-path) | Exits with a message that it is not part of this build. `ax ship --evaluate`, `--ci` and `--draft` work |
| [`ax upgrade`](#ax-upgrade-version) | Exits with the installer command to run for the newest build. The update notice after other commands is off too |

These commands belong to the full ax. Their sections below are marked "Full ax only" and are kept for installations that still run it.

The headless installer (`install-slim.sh`) installs the binary only. It does not configure agents; run [`ax install`](#ax--ax-install) yourself for that.

## Which project a command uses

Without `--path`, a command works on the nearest folder at or above the current one that holds a project (`.ax/ax.db`), never your home folder. A linked git worktree without its own project uses its main checkout's.

When a folder in between has its own `.ax` without a project in it (a scratch folder, a half-finished `ax init`), ax says on stderr which project it uses instead, once per command. Run `ax init` in that folder for a project of its own, or pass `--path`.

![ax recall in a folder with its own empty .ax names the project above it that it uses](/screenshots/cli-project-in-use.png)

## Global options

![ax global init --help](/screenshots/cli-help-global-init.png)

| Flag | Description |
|---|---|
| `-h`, `--help` | Print help for `ax` or a subcommand |
| `-V`, `--version` | Print installed version (same as `ax version`) |

Running `ax` with **no subcommand** prints the logo, whether the current directory is indexed, and the commands to start with. It changes nothing; the installer is `ax install`.

## Which project a command uses

![ax mcp remote init without flags writes .ax/remote-mcp.json and prints the key once and the serve command](/screenshots/cli-remote-init-defaults.png)

A command given a `path` uses that path. Without one, a command that reads or updates a project (`status`, `query`, `callers`, `explore`, `recall`, `policy`, `spec`, `neural`, `daemon`, `db`, …) and the agent hooks use the nearest directory at or above the current one that holds `.ax/ax.db`, the same way the MCP server finds its project. `~/.ax` is the global ax folder and is never taken for a project. So these commands work from any subdirectory of a project.

`init`, `install`, `uninit`, `index`, `sync`, `ship` and `bootstrap` act on the current directory itself and never reach up into a parent project.

## Environment variables

![ax daemon status --help](/screenshots/cli-help-daemon-status.png)

| Variable | Effect |
|---|---|
| `AX_FORCE_COLOR=1` | Force ANSI colors |
| `AX_UNICODE=1` | Force Unicode spinners/glyphs on Windows |
| `AX_ASCII=1` | Force ASCII glyphs everywhere |
| `NO_COLOR` | Disable ANSI colors. Without it, output to a pipe or file is not colored either: stdout and stderr are each colored only while they are a terminal, so `ax status \| less` and `ax status 2>/dev/null` keep the redirected stream plain |
| `AX_NO_BANNER=1` | Hide the logo in `ax`, `ax --help`, `ax install` and `ax version` |
| `AX_NO_UPDATE_CHECK=1` | Skip background upgrade notices after commands |
| `AX_NO_POLICY=1` | Skip policy injection in prompt-hook |
| `AX_NO_POLICY_CAPTURE=1` | Skip directive capture hints in prompt-hook |
| `AX_READ_GUARD=off` | Disable the read-guard hook (every Read/Grep passes) |
| `AX_READ_GUARD_STATE` | Path of the read-guard state file (default `<project>/.ax/read-guard.json`; `~/.ax/read-guard.json` outside an ax project) |
| `AX_POLICY_MAX_CHARS` | Cap contextual policy inject (default `16000`). Always-apply rules are never hard-truncated. |
| `AX_DAEMON_EXE_CHECK_MS` | How often the MCP daemon checks whether its binary was replaced, in milliseconds (default `30000`; `0` turns the check off). See [`ax daemon`](#ax-daemon-path-statusstoprestart) |
| `AX_TELEMETRY=0` / `DO_NOT_TRACK=1` | Disable anonymous telemetry |
| `AX_MS_CLIENT_ID` | Optional custom Azure AD public client ID for OneDrive policy share — defaults to the built-in Microsoft app if unset |
| `AX_OFFLOAD_URL`, `AX_OFFLOAD_KEY`, … | Override explore offload settings |

## Configuration files

![ax mcp remote serve in a folder without a configuration names the places it looked and suggests ax mcp remote init](/screenshots/cli-remote-serve-no-config.png)

| File | Scope | Contents |
|---|---|---|
| `~/.ax/config.json` | Global | `index`, `offload`, `policy.storage` |
| `<project>/ax.json` | Per-project | `share`, policy overrides, `memory.perTurn`, `memory.chatTurns` — each project has its own remote share config |
| `<project>/.ax/` | Per-project | `ax.db`, lock file, optional `policy/`. `.ax/.gitignore` keeps everything except `policy/` out of git |

See [Configuration](/getting-started/configuration/) for the full schema.

---

## Install & uninstall

![AX_VERIFY=require refuses an install it cannot check](/screenshots/cli-installer-verify.png)

### `ax` / `ax install`

![ax install --help](/screenshots/cli-help-install.png)

Interactive installer — writes MCP config for detected AI agents (Cursor, Claude Code, Codex, opencode, Gemini CLI, Antigravity, Kiro, Hermes, VS Code Copilot, Windsurf, Zed). Does **not** index a project. After `ax install`, run `ax init` in each directory where you want to use ax. Prompt-hook and stop-hook are Claude Code-specific. `--target vscode` also adds the `ax` server to the GitHub Copilot CLI's `~/.copilot/mcp-config.json` (`$COPILOT_HOME/mcp-config.json` when set), so a Copilot CLI chat outside a VS Code workspace starts it too; other servers in that file are kept, and a changed file is first copied to `mcp-config.json.ax-backup-<seconds>`. It also writes `~/.copilot/instructions/ax.instructions.md`, which tells Copilot to start with `ax_preflight`, to make rules, skills and agents in ax and to keep memories in ax; a file of that name without ax's marker line is yours and is left alone. `--target vscode-user` (opt-in, never detected and not part of `--all`) adds ax to the VS Code user `mcp.json` (`~/Library/Application Support/Code/User/mcp.json` on macOS, `%APPDATA%\Code\User\mcp.json` on Windows, `~/.config/Code/User/mcp.json` on Linux; Insiders too when it is there) without a workspace path, so a Copilot chat without a workspace gets the [projectless preflight](#ax-preflight); a changed file is backed up first. The machine rule `policy-lives-in-ax` (and `ax-only-memory` when GitHub Copilot is used here) is switched on only when you choose rules and skills: `ax init --with policy`, or `ax rules enable policy-lives-in-ax --machine`. The turn hooks for [per-turn memories](/guides/memory/#per-turn-memories) are added for Cursor and Claude Code. The [read-guard hook](#ax-read-guard) is added for every agent that can block a tool call: Cursor, Claude Code, VS Code Copilot, the Copilot CLI, Codex, Gemini CLI, and Windsurf. See [Integrations](/reference/integrations/) for per-agent details.

| Argument / flag | Type | Description |
|---|---|---|
| `--yes` | flag | Non-interactive: skip prompts, install detected agents |
| `--all` | flag | Configure every supported agent, not only detected ones |
| `--target <id>` | string | Wire a single agent (e.g. `vscode`, `cursor`); ids are case-insensitive |
| `--path <dir>` | string | Project root for workspace MCP files (default: current directory). |
| `--no-statusline` | flag | Do not set Claude Code's status line to [`ax statusline`](#ax-statusline); it stays off on upgrade (also `AX_NO_STATUSLINE=1`) |
| `--shared-policy` | string | Register a shared global location (a folder or a team policy git address) for every project; see [`ax policy shared`](#ax-policy-shared) |
| `--mode <mode>` | `full` \| `cli-only` | `full` (default) wires MCP/hooks; `cli-only` (also `cli_only`, any case) seeds IDE instruction files and the same Claude/Cursor agent hooks as `full` (opt out with `AX_CLI_ONLY_NO_HOOKS=1`), without MCP server configs, plugins or daemons (all supported IDEs — see [CLI-only mode](/guides/cli-only/)). Any other value is rejected |

For Claude Code, install also sets the [status line](#ax-statusline) to `ax statusline`, which records Claude's plan limits; a status line you had keeps running first. `ax init` (when it runs the agent installer) and `ax upgrade` do the same; `--no-statusline` or `ax statusline uninstall` turns it off.

Agent configs and hooks get the first `ax` on your `PATH`, exactly as found there: a shim such as `~/.local/bin/ax` stays the shim, so a later upgrade of the binary behind it needs no reinstall. With no `ax` on `PATH`, the binary running the install is written, and the report says so. When the two differ, the report names both. A Claude Code hook whose `ax` path is stale is repaired in place; your own hooks stay as they are.

```bash
ax install
ax install --yes
ax install --yes --all
ax install --target vscode
ax install --yes --target vscode --path .
ax install --target vscode-user
ax install --mode cli-only
ax install --mode cli-only --target vscode
ax install --mode cli-only --target cursor
ax install --mode cli-only --target windsurf
```

`--mode cli-only` with no `--target` seeds every distinct IDE instruction surface plus the shared `AGENTS.md` / `.agents/skills/ax-cli` skill. It never writes MCP server configs. Full file matrix: [CLI-only mode](/guides/cli-only/).

### `ax uninstall`

![ax uninstall --help](/screenshots/cli-help-uninstall.png)

Remove ax entries from agent MCP configuration files. Does not delete `~/.ax` or project `.ax/` indexes.

```bash
ax uninstall
```

---

## Project lifecycle

![Adopting a global rule whose id the project already has asks first](/screenshots/ax-admin-shared-routes-replace.png)

### `ax init [path]`

![ax init --help](/screenshots/cli-help-init.png)

`ax init --all` is what the full ax installer and `ax upgrade` (full ax only) run after the binary is in place. It walks four levels under your home directory, skips hidden folders and dependency folders, and refreshes every directory that already has `.ax/ax.db`. A git repository or other software project without that database is left untouched. It does not prompt. A nested package inside an existing ax project is left to that project. `AX_SKIP_PROJECT_INIT=1` skips the scan. When a project cannot be refreshed, the others are still refreshed and the command ends with exit status 1 and the number of failed projects. A setup step that `ax init` cannot do (for example seeding the default policy into a folder it cannot write) is reported as "skipped" with the reason. After `ax install`, run `ax init` in each directory where you want to use ax. `--all` does not do that.

**After a new ax is installed**, each project needs one `ax init` again, so the rules, skills and agent files ax wrote are brought up to date. A successful `ax init` records its version in `.ax/init-version`. While that version is older than the installed ax, or missing, `ax`, `ax status` and (on a terminal) other commands say so. `ax` without arguments then lets you choose on a terminal: this project, every ax project (`ax init --all`), or later. Nothing runs by itself, and off a terminal nothing is asked. For this project the choice keeps the mode, the rules and skills, and whether it has git hooks. [AX Admin](/admin/system-environments/#after-a-new-ax) offers the same per project.

Initialize a project with only what ax needs to run through MCP or the CLI: create `.ax/` (database, lock, `ship.toml`), index the project, install git hooks, and connect the IDEs found on this computer. Everything else is an **extra** that is off unless you choose it: rules and skills, stack rules, the Cursor savings hook with the savings log import, and the Claude Code status line.

**The hard choice: MCP or CLI.** On a terminal, a new project is asked first how its agents use ax: **MCP** (the ax MCP server, recommended) or **CLI only** (the `ax` command with the instruction files and hooks the agents need, no MCP server; see [`ax install --mode cli-only`](#ax-install)). `--mode mcp` or `--mode cli` answers it up front. The answer is saved in `ax.json` as `agents.mode`, and the next `ax init` uses it without asking. Without a terminal a new project gets MCP.

**Extras, off by default.** After the mode, a new project gets one question: *Add extras?* The answer defaults to no. Yes opens a checklist of the four extras, all unticked; `--with` chooses them up front:

```bash
ax init                                   # asks MCP or CLI, then extras (default: none)
ax init --mode cli --non-interactive      # CLI only, nothing else
ax init --mode mcp --with policy,statusline
ax init --with stacks,savings
```

| Extra | What it adds |
|---|---|
| `policy` | Optional rules and skills: the profile picker below. Also switches the machine rule `policy-lives-in-ax` on (and `ax-only-memory` when GitHub Copilot is used here) |
| `stacks` | Stack rules and skills for the languages and frameworks found in the folder |
| `savings` | The Cursor savings hook (`ax savings hook install`) and the Claude and Cursor savings log import (`ax savings import --all`). A workspace init runs it once, after every member |
| `statusline` | Claude Code's status line runs [`ax statusline`](#ax-statusline) |

An existing project is asked nothing and keeps what it has: its rules, skills and stacks, and a status line that already runs `ax statusline` (a moved ax binary gets its new path). Without a terminal, or with `--non-interactive`, a new project gets no extras.

The git hooks (`post-commit`, `post-merge`, `post-checkout`) go where Git reads them: `.git/hooks` in a normal checkout, the shared hooks folder of the main repository in a linked `git worktree` or submodule. Lines you already have in a hook stay; ax adds its own lines below them, with the path to the ax binary in single quotes so any character in that path is safe for the shell. A hook that cannot be read as UTF-8 text is never rewritten: init reports it and leaves the file as it is. When `core.hooksPath` points at another folder (husky, lefthook and similar tools), ax writes no hooks and prints a warning; a leading `~` in that value is expanded the way Git does, and a value that names the default hooks folder (for example `.git/hooks`) is treated as unset, so ax installs its hooks there as usual; add `ax sync --quiet` to that tool's hooks yourself, or rely on the [file watcher](/guides/indexing/#stay-fresh-automatically).

A hook never fails or holds up the Git command that ran it. Every ax line ends in `--git-hook || true`: with `--git-hook` the command returns at once while a rebase, cherry-pick, revert, merge or bisect is in progress (Git runs the hooks for every step; the index is synced once the operation is done), and it exits 0 whatever happens, also when ax is missing or the gate fails. Git makes a failing `post-checkout` fail `git checkout`, so this matters most there. `post-checkout` runs only `ax sync`; the quality gate (`ax ship --evaluate --quiet`) runs after commit and merge. Hooks an older ax wrote are rewritten to this form by `ax init`, by the next `ax sync` and when the MCP server starts; your own lines stay.

```bash
ax init                     # writes or refreshes the hooks
cat .git/hooks/post-checkout
# #!/bin/sh
# '/usr/local/bin/ax' sync --quiet --git-hook || true
```

On **first init**, runs a full index. If `.ax/ax.db` already exists, runs an incremental `ax sync` instead — use `ax index` when you need a full rebuild.

`ax init` also writes `.ax/.gitignore`, so only `.ax/.gitignore` and the team policy in `.ax/policy/` can be committed. The database, logs, backups and `ship.toml` stay local. Lines you add yourself are kept and take precedence: add `!ship.toml` to share the quality-gate config. Your project's own `.gitignore` is not touched.

| Argument / flag | Type | Description |
|---|---|---|
| `path` | optional | Project root (default: current directory). Not used with `--all`. |
| `--workspace` | flag | Discover monorepo members (Cargo workspace + nested `.ax/`), write `members` to `ax.json`, and init each member |
| `--all` | flag | Initialize every project discovered under the home directory, without prompts |
| `--mode <mode>` | `mcp` \| `cli` | How agents use ax: the MCP server (default) or the `ax` command only. Saved as `agents.mode` in `ax.json` |
| `--with <extras>` | list | Extras beside what MCP or CLI needs: `policy`, `stacks`, `savings`, `statusline` (comma-separated). None by default |
| `--clean` | flag | Start with no optional skills or rules (the default for a new project) |
| `--profile <p>` | string | Skills and rules profile: `clean`, `recommended`, `full`, `custom`, `existing` |
| `--select <ids>` | list | Enable these skills and rules (comma-separated); with `--profile`, on top of it |
| `--import <file>` | path | Apply a selection saved with `ax configure --export` |
| `--non-interactive` | flag | Never prompt. A new project without other options starts clean |
| `--no-hooks` | flag | Do not add the git hooks that run `ax sync` after commit, merge and checkout. Keep the index fresh with `ax sync` or `ax sync --watch` instead |
| `--shared-policy` | string | Register a shared global location (a folder or a team policy git address) for every project; see `ax policy shared add` |

**Optional skills and rules.** Bundled skills and rules are optional; see [Optional skills and rules](/guides/skills-and-rules/). Only when the extra `policy` is chosen is a profile asked for (Custom opens a checklist), with the plan shown before anything is written. `--profile recommended`, `full`, `custom`, `--select` and `--import` choose that extra by themselves. Otherwise a new project is clean, and an existing project keeps its selection.

**IDEs are found, not asked.** `ax init` connects the IDEs and agents installed on this computer without a question and prints which ones it found: the CLI is on PATH, or the app is installed (`/Applications` on macOS, `%LOCALAPPDATA%\Programs` on Windows, the binary or `/usr/share` on Linux; Continue by its VS Code or Cursor extension). A config folder alone does not count, because ax creates those itself. Found IDEs are not saved, so an IDE you install later is found by the next `ax init`. The IDE bootstrap files (`.claude/CLAUDE.md`, `.cursor/rules/ax.mdc`, `GEMINI.md`, `.windsurfrules` and the like) are written only for the IDEs connected, which init records as `agents.connected` in `ax.json`; `AGENTS.md` comes with any IDE. In CLI mode the MCP-only files (`.cursor/rules/mcp-callmcp-shape.mdc`, `.continue/mcpServers/ax.json`) are not written.

- To choose the IDEs yourself, set `AX_INIT_IDES="cursor vscode"` (or `none`). That choice is saved in the project's `ax.json` as `agents.ides`, and the next `ax init` connects that list instead of the found IDEs.
- Every IDE that is left out of such a choice and still has ax configured is disconnected: ax removes its config from disk, the same way `ax uninstall` does, and lists the files. Most of those configs live in your home folder, so that IDE is disconnected for every project on the machine. IDEs without ax config are not touched.

```bash
ax init
ax init ./services/api
ax init --workspace
ax init --all
```


When an ax server is updating the index of an initialized project at that moment (it holds `.ax/ax.lock`), `ax init` and `ax init --all` leave the sync to it and say which process that is, instead of waiting up to three minutes for the lock and then failing.

### `ax configure [path]`

![ax configure --help](/screenshots/cli-help-configure.png)

Choose which optional bundled skills and rules a project (or, with `--machine`, this machine) uses. Without options on a terminal it opens the same picker as `ax init`; without a terminal it lists the state. Every change is shown as a plan first. See [Optional skills and rules](/guides/skills-and-rules/).

| Argument / flag | Type | Description |
|---|---|---|
| `path` | optional | Project root (default: the current project) |
| `--profile <p>` | string | `clean`, `recommended`, `full`, `custom` or `existing` |
| `--select <ids>` | list | Exactly these ids enabled; everything else switched off |
| `--enable <ids>` / `--disable <ids>` | list | Switch these on or off, keeping the rest |
| `--with-deps` | flag | Also enable what newly enabled items need |
| `--cascade` | flag | Also switch off what needs an item that is switched off |
| `--dry-run` | flag | Print the plan; change nothing |
| `--yes`, `-y` | flag | Apply without asking |
| `--json` | flag | Machine-readable plan and result |
| `--machine` | flag | `~/.ax/global_policy` (and `~/.cursor/skills`, `~/.ax/global.db`) instead of a project |
| `--export <file>` | path | Write the selection as JSON (`-` for stdout) |
| `--import <file>` | path | Apply a selection written by `--export` |
| `--non-interactive` | flag | Never prompt |

```bash
ax configure
ax configure --profile recommended --dry-run
ax configure --enable tdd --disable kubernetes-safety --yes
ax configure --export team.json
ax configure --machine --profile clean --yes
```

### `ax skills` / `ax rules`

![ax rules --help](/screenshots/cli-help-rules.png)

List, enable and disable optional bundled skills (`ax skills`) or rules (`ax rules`). Bare ids are resolved within that kind.

| Subcommand | Flags | Description |
|---|---|---|
| `list` | `--enabled`, `--disabled`, `--available`, `--json`, `--machine`, `--path <dir>` | Every bundled item with its state (`[x]` on, `[-]` off, `[ ]` never selected, `[!]` enabled but its file was deleted), category, description, dependencies and whether you changed it |
| `enable <ids…>` | `--all`, `--with-deps`, `--dry-run`, `--json`, `--machine`, `--path <dir>` | Write the items' files and re-index |
| `disable <ids…>` | `--all`, `--cascade`, `--dry-run`, `--json`, `--machine`, `--path <dir>` | Remove files ax wrote; move a file you changed to `.ax/policy-inactive/` |

```bash
ax skills list
ax rules list --disabled --json
ax skills enable systematic-debugging tdd
ax rules disable utf8-no-bom
ax rules enable old-coder-mandatory --machine --with-deps
```

### `ax bootstrap [path]`

![ax bootstrap --help](/screenshots/cli-help-bootstrap.png)

Apply the versioned architecture seed. The seed version is independent of the ax binary version. A second run does not duplicate entities, relationships, rules, or skills. The command does not start Pi. The seed entries in `.ax/domain-graph.json` are checked before any rule or skill file is written, so a failed check changes nothing. Problems in nodes and edges you wrote yourself (a missing summary, an edge to a missing node) are printed as warnings and do not stop the run. Rule ids in `.ax/seed/project.json` must be kebab-case.

| Argument / flag | Type | Description |
|---|---|---|
| `path` | optional | Project root (default: current directory) |
| `--dry-run` | flag | Print the seed plan and write nothing |
| `--verify` | flag | Check required entities, relationships, rules, and skills. Exit non-zero when any are missing |
| `--json` | flag | Machine-readable result (`seedVersion`, `status`, `entitiesCreated`, `relationshipsCreated`, `rulesCreated`, `skillsCreated`, `warnings`) |

```bash
ax bootstrap
ax bootstrap --dry-run
ax bootstrap --verify
ax bootstrap --json
```

### `ax uninit [path]`

![ax uninit --help](/screenshots/cli-help-uninit.png)

Remove the git sync hooks, then delete the `.ax/` directory. This permanently removes everything in `.ax/`: the index and stored memories (`ax.db`), project rules and skills (`policy/`), shared memories (`memory/`) and backups. The command lists what `.ax/` holds and asks before deleting. Without a terminal (a script or CI) it deletes nothing unless `--yes` is given. Only lines that run an ax binary (`ax`, or a path to a program named `ax`, `ax-…` or `ax_…`) with exactly the arguments ax writes are removed; your own lines, including your own `ax …` commands with other flags and other programs with the same arguments, stay, and a hook without ax lines is not rewritten. When a git hook cannot be cleaned (for example a hook that is not UTF-8 text), the command stops before `.ax/` is touched.

All worktrees of one repository (the main checkout and every linked `git worktree`) share a single hooks folder. When another worktree of the repository still has `.ax/`, uninit leaves the ax lines in those shared hooks, prints which checkout still uses ax, and only deletes this checkout's `.ax/`. In the checkout you uninitialized the hooks then exit silently. Running uninit in the last initialized worktree removes the ax lines.

| Argument | Type | Description |
|---|---|---|
| `path` | optional | Project root (default: current directory) |
| `--yes`, `-y` | flag | Delete without asking |

```bash
ax uninit
ax uninit --yes
ax uninit ./old-project
```

### `ax index [path]`

![ax index --help](/screenshots/cli-help-index.png)

Full re-index from scratch (scan → extract → resolve). Use when the watcher is off or after large git operations. Dot-directories such as `.git` and `.ax` are skipped; **`.scripts/` is indexed** (for example `.scripts/wcag`).

| Argument / flag | Type | Description |
|---|---|---|
| `path` | optional | Project root |
| `--force` | flag | Clear the database before indexing |
| `--quiet` | flag | No progress bar or summary |
| `--all` | flag | Index every workspace member listed in root `ax.json` |

```bash
ax index
ax index ./services/api --force
ax index --quiet
ax index --all
```

### `ax sync [path]`

![ax sync --help](/screenshots/cli-help-sync.png)

Incremental update — re-parses only changed files.

| Argument / flag | Type | Description |
|---|---|---|
| `path` | optional | Project root |
| `--quiet` | flag | No progress bar or summary |
| `--watch` | flag | Watch filesystem and auto-sync until Ctrl+C |
| `--all` | flag | Sync every workspace member listed in root `ax.json` |

Also refreshes git hooks when the memory-capture line is missing (idempotent upgrade path).

In a directory without `.ax/` (a fresh git worktree, for example), `ax sync --quiet` exits 0, prints nothing and creates nothing, so the git hooks stay silent there. Without `--quiet` it reports `project not initialized - run ax init` and exits 1.

When the index was built by another extraction version, `ax sync` re-indexes every file and first prints why (`full re-index: the index was built with extraction version 7 and this ax writes version 8, …`).

When stderr is not a terminal (CI, an agent's shell, output piped to a file), `ax sync` and `ax index` print plain progress lines instead of a progress bar: one per phase, one per finalize stage (`ax: finalize: contracts [12.0s]`), and the file count of a long phase every 10 seconds. A wait for another process's `.ax/ax.lock` is logged with the holder's pid, and again every 10 seconds; a finalize stage that takes longer than 5 seconds is logged when it ends.

A sync that touches JSON or YAML files runs the contract pass (OpenAPI, Protobuf, GraphQL) only when a touched file is a contract, or was one in the index; editing `package.json` or a data file does not rescan the project.

```bash
ax sync
ax sync --quiet
ax sync --watch
ax sync --all
ax sync 2>&1 | tee sync.log
```

### `ax watch [path]`

![ax watch --help](/screenshots/cli-help-watch.png)

Alias for `ax sync --watch`.

| Argument / flag | Type | Description |
|---|---|---|
| `path` | optional | Project root |
| `--quiet` | flag | No progress bar or summary |

```bash
ax watch
ax watch --quiet
```

### `ax plugins`

![ax plugins --help](/screenshots/cli-help-plugins.png)

Lists the project's extractor plugins (`.ax/plugins/<name>/plugin.toml`) and controls which ones may run. A plugin can run any command, so `ax index`, `ax sync` and the MCP server skip every plugin until you trust it. Trust is stored in `~/.ax/plugin-trust.json` per plugin folder and is bound to a hash of every file in that folder (`plugin.toml`, the scripts or wasm module it runs, and anything else there); changing, adding or removing any of them needs a new `ax plugins trust`. See [Extractor plugins](/guides/plugins/).

| Subcommand | Description |
|---|---|
| `list [path] [--json]` | Each plugin, its extensions, the command it runs, and whether it is trusted |
| `trust [--path <p>] [names…]` | Trust all plugins of the project, or only the named ones |
| `untrust [--path <p>] [names…]` | Remove the trust again |

```bash
ax plugins list
ax plugins trust terraform
ax plugins untrust
```

### `ax status [path]`

![ax status --help](/screenshots/cli-help-status.png)

Index statistics: node/edge/file counts, **document inventory by extension** (markdown, office, PDF, other opaque types), unresolved refs, pending sync, and last indexed time. When `.ax/integrity.json` records a database incident, the text and `--json` include it and name `ax db repair`. The project daemon runs a quick check once a day, and again after a crash. A broken full-text index, cue index, or vector map is rebuilt then. When the check finds damage in the file itself, it writes nothing and records an incident instead, because only `ax db repair` takes a backup before it rewrites the file. When the check cannot read the file (an I/O error or a timeout) and finds no damage, it writes nothing, records no incident, and runs again next time. Stored rows, including a dangling edge, wait for `ax db repair`. The incident file is written when something remains. A recorded incident also skips the background file watcher until a later check passes.

| Argument / flag | Type | Description |
|---|---|---|
| `path` | optional | Project root |
| `--json` | flag | Machine-readable JSON (`stats.docsByExtension`, `pendingFiles`, `initDue`) |

`initDue` is `null`, or `{ "lastVersion", "version" }` when the installed ax asks for an [`ax init`](#ax-init-path) in this project; the text then ends with that line.

```bash
ax status
ax status --json
```

### `ax unlock [path]`

![ax unlock --help](/screenshots/cli-help-unlock.png)

Clear a stale `.ax/ax.lock`. When nobody holds the lock it is cleared right away and no process is touched. When a live process holds it, `ax unlock` stops that process only, and only when it is an ax process: SIGTERM first, SIGKILL after 5 seconds. Other ax processes, such as MCP daemons of other projects, keep running. A lock held by something that is not ax is reported and left alone. Prefer `ax daemon restart` first — writers normally wait up to 180s for the lock and clear dead PIDs automatically.

| Argument | Type | Description |
|---|---|---|
| `path` | optional | Project root |

```bash
ax unlock
ax unlock ./repo-with-stale-lock
```

---

## Graph query

![ax query: symbols by name from a terminal](/screenshots/cli-query.png)

### `ax query <text>`

![ax query --help](/screenshots/cli-help-query.png)

Full-text symbol search (FTS5). For natural-language questions use `ax explore`.

| Argument / flag | Type | Description |
|---|---|---|
| `text` | required | Search string |
| `--kind` | string | Only nodes of this kind (`function`, `method`, `class`, `struct`, `file`, …); an unknown kind is an error |
| `--limit` | number | Max results |
| `--json` | flag | JSON array output |

```bash
ax query UserService
ax query "handleRequest" --kind function --limit 10
ax query auth --json
```

A symbol with exactly the name you search for comes first. A C# or C++ namespace that several files add to is one result, from the file with the shortest path. With `--kind module` (C#) or `--kind namespace` (C++) you get every file that adds to it. `ax_search` does the same, with `kind:module` in its `query`.

### `ax explore [query…]`

![ax explore --help](/screenshots/cli-help-explore.png)

Natural-language explore — same output shape as the `ax_explore` MCP tool. Optional BYO LLM offload via `ax offload` rewrites the text answer; `--json` prints the structured result and never calls the offload API.

| Argument / flag | Type | Description |
|---|---|---|
| `query` | optional (words) | Question or symbol names (multi-word allowed) |
| `--json` | flag | Structured JSON |

```bash
ax explore "how does auth flow work"
ax explore ax_preflight token savings --json
```

### `ax node [name]`

![ax node --help](/screenshots/cli-help-node.png)

One symbol's details, or a file with line numbers and dependents — same as `ax_node` MCP.

| Argument | Type | Description |
|---|---|---|
| `name` | optional | Symbol name or file path |

```bash
ax node handleRequest
ax node crates/ax-cli/src/main.rs
```

### `ax files`

![ax files --help](/screenshots/cli-help-files.png)

List indexed files and detected languages.

| Flag | Type | Description |
|---|---|---|
| `--json` | flag | JSON with paths and languages |

```bash
ax files
ax files --json
```

### `ax context <task>`

![ax context --help](/screenshots/cli-help-context.png)

Build task-oriented markdown context for agent prompts.

| Argument | Type | Description |
|---|---|---|
| `task` | required | Task description |

```bash
ax context "add rate limiting to the login endpoint"
```

### `ax callers <symbol>`

![ax callers --help](/screenshots/cli-help-callers.png)

Find symbols that call the given function/method/class. Output is JSON.

| Argument | Type | Description |
|---|---|---|
| `symbol` | required | Symbol name |

```bash
ax callers handleRequest
```

### `ax callees <symbol>`

![ax callees --help](/screenshots/cli-help-callees.png)

Find symbols called by the given function/method. Output is JSON.

| Argument | Type | Description |
|---|---|---|
| `symbol` | required | Symbol name |

```bash
ax callees run_preflight
```

### `ax impact <symbol>`

![ax impact --help: one of the next commands to try](/screenshots/cli-help-impact.png)

Blast-radius subgraph — what breaks if you change this symbol. Output is JSON.

| Argument | Type | Description |
|---|---|---|
| `symbol` | required | Symbol name |

```bash
ax impact AuthService
```

### `ax cycles`

![ax cycles --help](/screenshots/cli-help-cycles.png)

List call-graph cycles: strongly connected components with more than one symbol, printed as `a → b` chains. Same engine as the `ax_cycles` MCP tool.

| Flag | Type | Default | Description |
|---|---|---|---|
| `--limit` | number | `50` | Max cycles to report |
| `--json` | flag | — | Machine-readable JSON |

```bash
ax cycles
ax cycles --limit 10 --json
```

### `ax path <from> <to>`

![ax path](/screenshots/cli-run-path.png)

Shortest path between two symbols over Calls / References edges. Prints the chain, or an error when either symbol is not in the index. Same engine as the `ax_path` MCP tool.

| Argument / flag | Type | Description |
|---|---|---|
| `from` | required | Start symbol |
| `to` | required | End symbol |
| `--json` | flag | Machine-readable JSON |

```bash
ax path handleRequest saveUser
ax path handleRequest saveUser --json
```

### `ax api <module>`

![ax api --help](/screenshots/cli-help-api.png)

Public API surface of a module: exported symbols whose file path starts with the given prefix, with kind and file. Same engine as the `ax_api` MCP tool.

| Argument / flag | Type | Default | Description |
|---|---|---|---|
| `module` | required | — | Module name or path prefix (for example `src/auth`) |
| `--limit` | number | `200` | Max exported symbols |
| `--json` | flag | — | Machine-readable JSON |

```bash
ax api src/auth
ax api crates/ax-share/src --limit 50 --json
```

---

## Architecture insights

![The map with the domain overlay](/screenshots/ax-admin-page-code-architecture-tab-domain.png)

Whole-graph analysis built on the same engine as the `ax_insights` / `ax_report` MCP tools. In ax-admin, the **Insights** page shows the communities and the most connected nodes. See [Architecture Insights](/guides/architecture-insights/).

### `ax insights [path]`

![ax insights --help](/screenshots/cli-help-insights.png)

Detect subsystems (Leiden community detection), rank **god nodes** (most-connected concepts by in+out degree), and flag **surprising connections** (edges that cross both a community and a top-level module boundary).

| Argument / flag | Type | Default | Description |
|---|---|---|---|
| `path` | optional | cwd | Project root |
| `--resolution` | number | `1.0` | Cluster granularity — higher yields more, smaller communities |
| `--god-limit` | number | `20` | Max god nodes to show |
| `--surprising-limit` | number | `20` | Max surprising connections to show |
| `--json` | flag | — | Machine-readable JSON |

Community assignments are persisted (`node_communities` table) and only recomputed after `ax index` / `ax sync` or when you re-run with a different `--resolution`.

```bash
ax insights
ax insights --resolution 1.4 --god-limit 30
ax insights --json
```

### `ax report [path]`

![ax report --help](/screenshots/cli-help-report.png)

Render a full Markdown architecture report: god nodes, communities with member counts, surprising connections, dead code, an unresolved-refs summary, and a set of suggested questions templated from the top god nodes and communities.

| Argument / flag | Type | Default | Description |
|---|---|---|---|
| `path` | optional | cwd | Project root |
| `--out` | string | `AX_REPORT.md` | Output file at project root |
| `--resolution` | number | `1.0` | Cluster granularity |
| `--stdout` | flag | — | Print to stdout instead of writing a file |

```bash
ax report
ax report --out docs/ARCHITECTURE.md
ax report --stdout
```

### `ax validate [path]`

![ax validate](/screenshots/cli-run-validate.png)

Graph hygiene report: isolated symbols (no call or import edges), dangling edges (an edge whose target is missing), and orphan docs (Markdown with no documents / references edges). Use `--ci` to fail a pipeline on a dirty graph. Counts are always complete; the lists are capped at 200 isolated symbols and 100 orphan docs (`isolatedCount` and `orphanDocsCount` in `--json` carry the full numbers).

| Argument / flag | Type | Default | Description |
|---|---|---|---|
| `path` | optional | cwd | Project root |
| `--ci` | flag | — | Exit non-zero when dangling edges or isolated symbols exist |
| `--json` | flag | — | Machine-readable JSON |

```bash
ax validate
ax validate --json
ax validate --ci
```

### `ax export okf [path]` / `ax export concepts [path]`

![ax export concepts --help](/screenshots/cli-help-export-concepts.png)

Export an **Open Knowledge Format (OKF)** Markdown bundle from the indexed graph — one YAML-frontmatter page per concept with Calls / Called by links. Configure the relative output path under `okf` in `ax.json` (default `.ax/knowledge`). See [Open Knowledge Format (OKF)](/guides/okf/).

| Argument / flag | Type | Default | Description |
|---|---|---|---|
| `path` | optional | cwd | Project root |
| `--out` | path | `okf.outDir` or `.ax/knowledge` | Output directory |
| `--limit` | int | `0` | Max concepts (`0` = all) |
| `--check` | flag | — | Validate `index.md` + relative links |
| `--ci` | flag | — | With `--check`: exit non-zero on issues |
| `--publish-wiki` | flag | — | Publish bundle to `okf.azdoWiki` git remote |
| `--dry-run` | flag | — | With `--publish-wiki`: preview only |
| `--no-push` | flag | — | Commit wiki locally without push |
| `--json` | flag | — | Machine-readable output for check/publish |

```bash
ax export okf
ax export okf --out knowledge
ax export okf --check --ci
ax export okf --publish-wiki --dry-run
ax export concepts
```

`ax export concepts` is an alias for `ax export okf`.

### `ax export graph [path]`

![ax export graph --help](/screenshots/cli-help-export-graph.png)

Export the knowledge graph for external tools. Includes Leiden community ids, degree, and god-node flags.

| Argument / flag | Type | Description |
|---|---|---|
| `path` | optional | Project root |
| `--format` | string | `html` \| `json` \| `dot` \| `graphml` \| `gexf` \| `cypher` \| `mermaid` \| `plantuml` (default: `json`) |
| `--out` | path | Output file (default depends on format) |
| `--resolution` | float | Cluster granularity (default: `1.0`) |
| `--limit` | int | Max nodes by degree (default: `3000`) |

```bash
ax export graph --format json
ax export graph --format graphml --out graph.graphml
ax export graph --format cypher --out import.cypher
ax export graph --format mermaid --out graph.mmd
```

### `ax export graph-html [path]`

![ax export graph-html --help](/screenshots/cli-help-export-graph-html.png)

Export the graph as a single self-contained, interactive HTML file (inline JSON + a small force-directed renderer) — portable, no server required. Node color = community, node size = degree, docs render as distinct squares.

| Argument / flag | Type | Default | Description |
|---|---|---|---|
| `path` | optional | cwd | Project root |
| `--out` | string | `graph.html` | Output file |
| `--resolution` | number | `1.0` | Cluster granularity |
| `--limit` | number | `3000` | Max nodes to include (top by degree) |

```bash
ax export graph-html
ax export graph-html --out graph.html --limit 1500
```

---

## Memory vault

![The Vault with a memory open](/screenshots/ax-admin-page-memory-vault.png)

See the [Memory vault guide](/guides/memory/).

### `ax remember <text>`

![ax remember --help](/screenshots/cli-help-remember.png)

Store a durable project memory (decision, fix, convention). Flags similar existing memories so contradictions get updated instead of duplicated.

| Argument / flag | Type | Description |
|---|---|---|
| `text` | optional | The memory content — what to remember and why. Omit with `--confirm`. An empty text is refused. A value that looks like a credential is stored as `[redacted]` |
| `--title` | string | Short title (defaults to first line) |
| `--kind` | string | `decision` \| `bug_fix` \| `architecture` \| `convention` \| `note` |
| `--tag` | string (repeat) | Tag |
| `--file` | string (repeat) | Related file path |
| `--trigger` | string (repeat) | Exact cue name. Same as `ax_remember` `triggers` |
| `--topic` | string | Add the title as a dated line to this [project memory](/guides/project-memory/) note, such as `release-flow`. Same as `ax_remember` `topic` |
| `--confirm` | string | Confirm a candidate memory by id. Same as `ax_remember` `action=confirm` |
| `--purge` | string | Purge a memory by id (row, cues, links, vectors, tombstone). The lines ax derived from it in the project notes (`.ax/memory/`) go too; the answer counts them in `noteLinesRemoved`. Same as `ax_remember` `action=purge` |
| `--when` | string | Prospective trigger (`file:glob` \| `symbol:name` \| `error:pat` \| `command:pat`). Stored as a `when:` tag. A file glob matches the whole project-relative path: `*` stays within one folder, `**` spans folders, and a pattern without `/` (`*.sql`, `Cargo.toml`) matches the file name in any folder. For the other kinds, a glob must match the whole value and plain text matches anywhere in it |
| `--operation-id` | string | Idempotency key, also the memory id (letters, digits, `.`, `_`, `-`; at most 128). A retry with the same id stores nothing new and answers `replayed`. An offline event with this `event_id` is later counted as already imported. Same as `ax_remember` `operationId` |
| `--path` | string | Project folder to store the memory in (default: the project of the current folder) |
| `--json` | flag | JSON output, including `suggested_triggers` on a saved memory |

```bash
ax remember "We use tiktoken o200k_base for token counts" --kind decision --tag tokenizer
ax remember "Sonar proxy strips Content-Encoding after decompression" --kind bug_fix --file crates/ax-web/src/sonar_proxy.rs
ax remember "Release only from main after CI is green" --kind decision --topic release-flow
```

### `ax recall [query]`

Exact cue, id, or free-text search. `--cue` and `--id` see every tier, including a demoted turn. `--depth archive` searches only the archive and is not what preflight injects. `--depth backup` searches zstd/JSONL snapshots under `.ax/backups/memory/` (also not injected).

| Argument / flag | Type | Default | Description |
|---|---|---|---|
| `query` | optional | — | Free-text query. Same as `ax_recall` `query` |
| `--cue` | string | — | Exact trigger, title, or tag. Same as `ax_recall` `cue` |
| `--id` | string | — | Full body and its cues. Same as `ax_recall` `id` |
| `--depth` | `hot` \| `archive` \| `backup` | `hot` | `archive` searches the permanent tier. `backup` searches memory snapshots. Same as `ax_recall` `depth` |
| `--limit` | number | `5` | Max results (≤50) |
| `--session` | string | — | Only memories written in this session. Same as `ax_recall` `fromSession` |
| `--turn` | string | — | Only memories of this turn. With `--session` it needs no query |
| `--file` | string | — | Only memories that name this file. Without a query it lists the turns that changed it, newest first (`--kind` lists another kind) |
| `--symbol` | string | — | Only memories that name this symbol word for word |
| `--kind` | string | — | Only memories of this kind, for example `decision` |
| `--all` | flag | — | With `--kind`: every memory of that kind, newest first, unranked and without `--limit`'s cap. For a full dedupe pass or an export. Same as `ax_recall` `all` |
| `--since` / `--until` | date, period or epoch ms | — | Only memories written in this period: every one of them that holds the query's words, up to `--limit`. A date (`YYYY-MM-DD`) or a period in English or Dutch (`yesterday`, `vorige week`, `last 3 days`); see [periods](#periods) |
| `--json` | flag | — | JSON output (`matches` with `sessionId` and `turnId` where known, `cues`) |

A turn memory keeps the first 4,000 characters of a request. When no recalled memory holds the query word for word, recall looks in the recorded conversations of the project and puts first the turn whose request holds it, so a word from the middle or the end of a long request still leads to its turn. A full commit id finds the turn and the commit memory that name its short form.

![ax recall finds the turn of a long request by a word from its middle](/screenshots/cli-recall-long-request.png)

```bash
ax recall --cue reinstall-all
ax recall --session axs_1a2b3c4d5e6f7a8b --turn trn_1a2b3c4d5e6f7a8b
ax recall "why tiktoken"
ax recall --id mem-123 --json
ax recall "old graph change" --depth archive
ax recall "lock" --since "vorige week"
ax recall "purged phrase" --depth backup
ax recall --file src/ledger.rs --json
ax recall --kind decision --all --json
ax recall f9ab242fa34f66d9a0ccc1bc0b5eb203112671ba
```

### `ax model list|check|pull|use|off|remove|status|preflight`

The [local models](/guides/semantic-search/): embedding models for search by meaning (they cannot write text) and answer models that write short answers. Same code as the MCP tool `ax_neural_model` and **Settings → Local models** in AX Admin. Every subcommand takes `--json`. An answer model never replaces the agent in your IDE; it only helps ax find and present information.

| Command | Description |
|---|---|
| `ax model list` | The models ax knows, by what they can do (Search by meaning, Writes answers): size, speed, license, languages, installed, on |
| `ax model check [id]` | Whether the GitHub release and the Hugging Face fallback can be reached, or the error |
| `ax model pull [id] [--from <folder>] [--use]` | Download (GitHub, Hugging Face as fallback) or copy from a folder; SHA-256 checked. `--use` turns semantic search on |
| `ax model use <id>` | Turn semantic search on with an installed embedding model, or use an installed answer model for answers |
| `ax model off [--answers]` | Turn semantic search off (or answers, with `--answers`); the files stay |
| `ax model preflight [off\|mcp\|all] [--budget <ms>]` | Where the answer model helps preflight and how long preflight waits for it (default `all`, 250 ms) |
| `ax model remove <id>` | Delete a model |
| `ax model status` | What semantic search does now |

Without an id, `check` and `pull` use the recommended model, `multilingual-e5-small`. `AX_MODELS_DIR` moves the models folder (default `~/.ax/models`).

![ax model list](/screenshots/cli-model-list.png)

```bash
ax model check
ax model pull --use
ax model pull multilingual-e5-small --from ~/Downloads/ax-models --use
ax recall "wanneer onderzochten we database vergrendeling"
ax model pull qwen2.5-1.5b-instruct --use
ax model preflight all --budget 250
```

### `ax answer <question>`

![ax answer --help](/screenshots/cli-help-answer.png)

A short Markdown answer from the [answer model](/guides/semantic-search/#answers), streamed to the terminal. ax finds the history and memories for the question first; the model only words them, in the language of the question, starting with one reaction emoji. Prints tokens and tokens per second at the end. `--json` prints `{text, reaction, done, tokens, tokensPerSec}` at the end instead. Without an answer model it says how to get one.

```bash
ax answer "wat heb ik gisteren gedaan?"
ax answer --json "which decision did we make about pull requests?"
```

### `ax history [query]`

What did I do when: dated agent turns (prompt, outcome, files, commits), chats and git commits, by period, topic, file, symbol, agent, folder, commit or session, newest first. See [Memory](/guides/memory/#what-did-i-do-when).

```text
ax history [QUERY] [--since X] [--until Y] [--all] [--agent NAME] [--folder TEXT] [--commit HASH_OR_TEXT]
           [--from-session ID] [--conversations] [--session ID] [--kind user|assistant|tool] [--all]
           [--depth hot|archive] [--limit N] [--cursor CURSOR] [--json]
```

| Argument / flag | Type | Default | Description |
|---|---|---|---|
| `query` | optional | — | A period, a file path, a symbol name or a topic, or a topic with a period in it (`"release flow last month"`). Optional when a filter or `--id` is given |
| `--since` | date or period | — | Only entries on or after this date or the start of this period |
| `--until` | date or period | — | Only entries on or before this date or the end of this period (the whole day counts) |
| `--agent` | string | — | Only the chats of this agent, such as `copilot`, `claude-code` or `cursor` |
| `--folder` | text | — | Only chats and commits of folders whose path holds this text, such as `ax-validator`. It narrows this project; add `--all` to reach another project or folder |
| `--all` | flag | off | Chats and commits of every project and folder on this machine. Without it the answer holds this project only: a chat of another project is not found from here |
| `--commit` | hash or text | — | That commit, and the turns that made it. A short or full hash, or words of the commit message |
| `--from-session` | string | — | Only this session: its turns, chats and commits. Same as `ax_history` `fromSession` |
| `--conversations` | flag | — | Search the requests and answers of every session instead of turns and commits. Every word of the query must be in the entry, in any letter case; an entry holding the query word for word comes first, then newest first |
| `--session` | string | — | With `--conversations`: only this session |
| `--kind` | `user` \| `assistant` \| `tool` | — | With `--conversations`: only requests, answers, or tool entries |
| `--all` | flag | — | Every project and folder on this machine, not only this project. Same as `ax_history` `allProjects` |
| `--limit` | number | `20` | Max entries (1–50; 1–100 with `--conversations`). For a period overview: the requests on one page, newest first (default 500, 1–2000) |
| `--cursor` | string | — | Period overview: the page before this one. A page holds the newest requests of the period. When the period holds earlier ones, the answer ends with a line that gives the cursor (`nextCursor` and `more: true` in `--json`); the same call with `--cursor` gives the earlier page. The pages hold every request exactly once. Same as `ax_history` `cursor` |
| `--id` | string | — | Show one turn memory with its full outcome |
| `--depth` | `hot` \| `archive` \| `backup` | `hot` | `archive` includes demoted turns, graph diffs, and activity; `backup` searches like `hot`. Same as `ax_history` `depth` |
| `--json` | flag | — | JSON output (`entries`, `count`; for a period the days with their chats, turns and commits; with `--conversations`: `hits`, `count`) |

The filters combine with a period and a topic.

```bash
ax history "last 30 days" --limit 500 --json
ax history "last 30 days" --limit 500 --json --cursor <nextCursor>
```

![ax history today --limit 1 shows one request and ends with the line that gives the cursor of the earlier page](/screenshots/cli-history-pages.png)

#### `ax history import`

Imports chats from a claude.ai data export (claude.ai → Settings → Privacy → Export data) into the history of your projects.

```text
ax history import <EXPORT> [--project PATH] [--dry-run] [--json]
```

| Argument / flag | Description |
|---|---|
| `EXPORT` | The export zip, or the `conversations.json` inside it (also the JSON of a claude.ai project export) |
| `--project` | Put every conversation of the export into this ax project, whatever it mentions |
| `--dry-run` | Count only: per project the conversations and the new turns; nothing is written |
| `--json` | The counts as JSON (`dryRun`, `conversations`, `skipped`, `projects`, `unassigned`) |

Without `--project`, a conversation goes to the known project whose path, repository or name it mentions most clearly. A conversation about ax that names no project waits under **Unassigned** (History page of AX Admin, or `ax_history` `action: "unassigned"`, `"assign"` and `"drop"`); other conversations are left out. Each request with Claude's answer becomes one turn of a session named after the conversation, with source `claude.ai` and the original times, in that project's `.ax/history.db`. Messages the claude.ai app adds itself (status lines, routing notices, activity) are not part of the answer. Importing the same export again adds only what is new: a conversation and a message are known by their claude.ai ids.

```bash
ax history import ~/Downloads/data-2026-12-12.zip --dry-run
ax history import conversations.json --project ~/code/my-app
```

With `--vendor` instead of an export, `ax history import` reads the chats each coding agent keeps on this machine ([Import agent chats](/guides/import-chats/)):

```text
ax history import --vendor <all|claude|codex|cursor-cli|cursor-ide|copilot-cli|vscode-copilot|gemini|opencode|antigravity|kiro|continue|zed|hermes|jetbrains[,…]> [--dry-run | --sources] [--since PERIOD] [--project PATH] [--json] [--quiet]
```

| Flag | Description |
|---|---|
| `--vendor` | `all`, or one or more agents separated by commas |
| `--dry-run` | Count per agent what would be added; nothing is written |
| `--sources` | Only the counts per agent (same as `--dry-run`) |
| `--since` | Only turns from this date (`YYYY-MM-DD`) or period on |
| `--project` | Only the chats of this ax project |
| `--json` | The report as JSON: per agent `vendor`, `label`, `detected`, `path`, `sessionsFound`, `newSessions`, `updatedSessions`, `newTurns`, `alreadyIndexed`, `unchangedSessions`, `unassignedSessions`, `defaultProjectSessions`, `lastImportMs`, `agentTurnsMarked`; for the run `autoLastMs` and `autoEveryMs` |
| `--quiet` | Print nothing (for hooks) |

`ax history --import-chats` is the same as `ax history import --vendor all`. Each agent's line of the text report ends with when its chats were last imported before this run (UTC time and how long ago, or `never imported before`). The report then says how many chats in total wait under Unassigned, and when the automatic import last ran: it runs when history is read (`ax history`, `ax_history`, AX Admin), at most every five minutes. `ax doctor` shows the same times in its `chat_import` check.

Copilot's prompt hook also fires for the prompts the agent sends its own subagents, so those were recorded as requests. After it imports a Copilot chat, ax marks the hook turns of that chat whose prompt the transcript does not have, inside the transcript's time span, as `origin = agent`: never deleted, and left out of History's requests. The report names how many it marked. The turn records keep `origin`, so a client can show or filter them.

```bash
ax history import --vendor copilot-cli
# Copilot CLI: 3 chat(s) found; imported 2 new turn(s) (0 new chat(s)); 14 already indexed; 1 hook turn(s) the transcript does not have marked as agent prompts; last import before this run 2026-12-18 09:10 UTC (12 min ago)
# Automatic import: runs when history is read (ax history, ax_history, AX Admin), at most every 5 min; last ran 2026-12-18 09:12 UTC (10 min ago)
```

#### `ax history unassigned` and `ax history assign`

```bash
ax history unassigned [--json]                              # chats that name no ax project
ax history assign <id> [--project PATH] [--dry-run] [--json] # write one into a project (this one by default)
```

An assigned chat keeps its project: when it goes on, its new turns go to that project instead of waiting under Unassigned again. `--dry-run` only counts the turns. `ax_history` `action: "assign"` takes `dryRun` too.

#### `ax history default-project`

```bash
ax history default-project [PATH] [--json]   # show, or set, where chats without a project go
ax history default-project --clear           # park them under Unassigned again
```

Chats that name no ax project go to this project instead of waiting under Unassigned. It is stored as `history.defaultProject` in `~/.ax/config.json`, is off until set, and must be an ax project. Chats parked earlier stay assignable. Same as `ax_history` `action: "default_project"` (`path`, `clear`). See [Import agent chats](/guides/import-chats/#a-default-project-for-chats-without-one).

#### `ax history coverage`

```bash
ax history coverage [--json]
```

Per agent: the chats in History, the chats parked under Unassigned and the last import, then where chats without a project go. `--json` gives `vendors` (`vendor`, `label`, `imported`, `parked`, `lastImportMs`), `parkedTotal`, `defaultProject` and `warning` (set from 10 parked chats on). Same as `ax_history` `action: "coverage"` and the `chat_coverage` check of `ax doctor`.

#### Periods

A period works in `--since`, in `--until` and inside the question itself. It can be English or Dutch:

| Period | Means |
|---|---|
| `today` / `vandaag` | Today |
| `yesterday` / `gisteren` | Yesterday |
| `eergisteren` / `the day before yesterday` | Two days ago |
| `this week` / `deze week` | Monday of this week until now |
| `last week` / `vorige week` | Monday to Sunday of the week before |
| `last month` / `vorige maand`, `this month` | That calendar month |
| `this year` / `dit jaar`, `last year` / `vorig jaar`, `in 2025` | That year (this year until now) |
| `in oktober`, `October 2025` | That month: the newest one that has begun, or the one of the year named |
| `begin november`, `half november`, `eind november` | Its first ten days, the next ten, the days from the 21st |
| `27 november`, `November 27th`, `3 december 2025` | That date; without a year the newest such day |
| `last Monday` / `afgelopen maandag`, `last weekend` | The newest one before today |
| `last 3 days` / `laatste 3 dagen`, `afgelopen twee weken`, `the last 2 months` | That stretch until now, today included |
| `since Monday` / `sinds maandag`, `sinds 1 december` | From there until now |
| `3 days ago` / `3 dagen geleden` | That one day, three days back (`1 day ago` is yesterday) |
| `two weeks ago` / `twee weken geleden` | That calendar week (`a week ago` is last week) |
| `a month ago` / `een maand geleden`, `2 maanden geleden` | That calendar month (`a month ago` is last month) |
| `a year ago` / `een jaar geleden` | That calendar year |
| `week 49`, `week 2 2025`, `the week before last` | That ISO week (of this year when it has begun), the calendar week two back |
| `last quarter` / `vorig kwartaal`, `this quarter`, `Q3`, `Q3 2025`, `derde kwartaal` | That calendar quarter (this quarter until now); without a year the newest one that has begun |
| `the 12th` / `de 12e` | That day of this month, or of last month when it is still to come |
| `gisteravond` / `gisterenavond` / `last night`, `gisterochtend`, `vanmiddag` | That part of yesterday or today |
| `2026-12-09` | That date |

A period alone gives an overview: every chat and commit of that period, per day. With a topic it gives the turns, commits and chats about that topic in that period. Inside a question a month, a week, a quarter or a date that names no year is read when it lies in the last half year, and a day still to come is no period ("merge het op 24 december" is a plan); in `--since` it is the newest one. A day of the month said alone ("on the 12th") is read in a question that asks about nothing else: in a task "the 3rd" is as often a line or a step.

```bash
ax history "vorige week"
ax history "release flow" --since "last month"
ax history --since 2026-12-01 --until 2026-12-07
ax history --agent copilot --since yesterday
ax history --all --folder ax-validator "last 3 days"
ax history --commit d3a22b86
ax history --from-session axs_1a2b3c4d5e6f7a8b
ax history review_language.rs
ax history --id turn-1a2b3c4d5e6f7a8b
ax history --conversations "late fees cents" --kind assistant
```

![ax history today --all lists per day the chats of every folder with their requests and answers, and the commits](/screenshots/cli-history-period.png)

A conversation hit names the date and time, the session, the entry kind and id, and about 240 characters around the match (`session`, `entry`, `kind`, `atMs`, `wordForWord`, `snippet` in JSON). `ax durable read --session <id>` gives the whole exchange. The search reads the conversations the agent hooks and `ax_durable` wrote for this project; a query takes at most 12 different words.

![ax history --conversations: an answer found across sessions](/screenshots/cli-history-conversations.png)

### `ax capture-git`

![ax capture-git --help](/screenshots/cli-help-capture-git.png)

Mine recent non-merge git commits into memories (the "why" behind changes). Skips trivial messages and already-captured commits; safe to re-run.

| Flag | Type | Default | Description |
|---|---|---|---|
| `--limit` | number | `100` | Number of commits to scan |
| `--quiet` | flag | — | No output (used by git hooks) |
| `--json` | flag | — | JSON output |

Runs automatically from **post-commit** and **post-merge** git hooks after `ax init`. Skips trivial messages and already-captured commits.

```bash
ax capture-git
ax capture-git --limit 50
ax capture-git --limit 1 --quiet    # same as the post-commit hook
```

### `ax notes`

The [project memory](/guides/project-memory/): a short index and one Markdown note per topic in `.ax/memory/` of the project, kept outside git for one person. `ax_preflight` shows the index and the notes a prompt is about.

| Command | Does |
|---|---|
| `ax notes` | List the notes: topic, description and date |
| `ax notes show <topic>` | Print one note |
| `ax notes set <topic> --description "..." --body "..."` | Create or replace a note. Without `--body`, the body is read from standard input |
| `ax notes append <topic> "line"` | Add one line to a note, and create it when it does not exist |
| `ax notes delete <topic>` | Remove a note and its line in the index |
| `ax notes preflight "<prompt>"` | Show the block `ax_preflight` would add for this prompt (at most 6000 characters) |

Every command takes `--json`. Same as MCP `ax_project_memory`.

```bash
ax notes set release-flow --description "How this project is released" --body "Run the Release workflow by hand after CI is green."
ax notes append release-flow "Publish the site after each release"
ax notes
ax notes preflight "how do we release?"
```

![ax notes lists the project memory notes and previews the preflight block for a prompt](/screenshots/cli-notes.png)

### `ax artifact`

![ax artifact --help](/screenshots/cli-help-artifact.png)

[Artifacts](/guides/project-intelligence/#artifacts): versioned plans, reports and overviews in `.ax/artifacts/<slug>/` (`v1.md`, `v2.md`, ... and `meta.json`), outside git. Same as MCP `ax_artifact`.

| Command | Does |
|---|---|
| `ax artifact` / `ax artifact list` | Every artifact, newest first |
| `ax artifact search <words>` | Artifacts about these words (title and topic count most) |
| `ax artifact show <slug> [--version N]` | One version, the newest without `--version` |
| `ax artifact create --title "..." [--kind plan] [--topic t] [--attach FILE]...` | A new artifact. Kinds: `plan`, `report`, `overview`, `spec`, `review`, `notes`, `document`. The body is read from `--body` or standard input. `--attach` copies a file (screenshot, HTML, data) into the artifact |
| `ax artifact update <slug> [--note "..."] [--attach FILE]... [--remove-attachment NAME]...` | A new version; the same text and attachments write none. With only `--attach` or `--remove-attachment` the text stays and nothing is read from standard input; a file with the name of an attachment replaces it |
| `ax artifact attachment <slug> <name> [--version N] [--out FILE]` | One attachment: its size, type, sha256 and stored path; `--out` copies it out |
| `ax artifact diff <slug> [--from N] [--to M]` | Unified diff of two versions (default: the two newest) |
| `ax artifact restore <slug> <N>` | Write version N again as the newest |
| `ax artifact delete <slug>` | Remove the artifact with every version and attachment. Files in its folder that ax did not write (an `assets/` folder made by hand) stay, and the answer names them |

Every command takes `--json`. `AX_SESSION` names the session a new version comes from. An attachment is at most 25 MiB, a version holds at most 200 MiB and 200 attachments; each file is kept once in `blobs/<sha256>` however many versions name it.

```bash
ax artifact create --title "Footer visual proof" --kind report --body "# Footer" --attach shots/home.png --attach shots/sheet.html
ax artifact update footer-visual-proof --attach shots/home.png --note "after the fix"
ax artifact attachment footer-visual-proof home.png --version 1 --out /tmp/home-v1.png
```

### `ax track`

![ax track --help](/screenshots/cli-help-track.png)

The [work tracker](/guides/work-tracker/): cached, append-only state of pull requests and work items, so an agent reads it in milliseconds instead of asking Azure DevOps or GitHub again every turn. Same as MCP `ax_track`. Keys are `pr:<repo>/<id>` and `wi:<project>/<id>`; reads also take `pr:<id>` when one repository has it.

| Command | Does |
|---|---|
| `ax track` / `ax track list` | Tracked entities, newest first. Filters: `--kind pr\|wi`, `--status`, `--own`, `--waiting-office-hours N` (open, published, no vote, waiting more than N office hours, Monday to Friday 09:00 to 17:00 local), `--older-than-min N`, `--limit` |
| `ax track get <key> [--max-age-min N]` | The snapshot with its age; `stale: true` when older than N minutes, and the newest own actions |
| `ax track history <key> [--types a,b] [--limit N]` | Every event of one entity, oldest first |
| `ax track put <key> [--snapshot JSON] [--fetched-utc T]` | Store a snapshot you just fetched (JSON from `--snapshot` or standard input). A snapshot that changes no field stores nothing; each changed field is one typed event (`published`, `vote_changed`, `state_changed`, ...) |
| `ax track event <key> <type> [--channel ..] [--post-id ..] [--thread-id ..] [--commit ..] [--vote ..] [--reviewer ..] [--url ..] [--note ..] [--at T]` | Record an own action: `review_request_sent`, `reminder_sent`, `thread_replied`, `comment_posted`, `pr_published`, `commit_pushed`, `vote_cast`, `work_item_updated` or `note` |

Every command takes `--json` and `--session`. No comment text and nothing that reads like a secret is stored. A cached value is never the basis of a final verdict (merge-ready, done) or of a write: fetch fresh first.

```bash
echo '{"status":"active","isDraft":false,"title":"Footer fix","reviewers":[{"name":"Ann","vote":0}]}' | ax track put pr:web/120876
ax track event pr:web/120876 review_request_sent --channel teams --post-id 1718
ax track get pr:120876 --max-age-min 15
ax track history wi:XM/1145699 --types state_changed
ax track list --own --waiting-office-hours 4
```

### `ax bridge`

The [agent bridge](/guides/bridge/): messages and tasks between agents on this machine, validated and stored append-only in `usage.db`. Same actions and answers as MCP `ax_bridge`. The calling agent is `--agent`, else `AX_AGENT`, mapped through the `ax_agent` field of the imported `agents.json`.

![ax bridge inbox](/screenshots/cli-bridge-inbox.png)

| Command | Does |
|---|---|
| `ax bridge send --to <agent\|any> --type <type> [--thread ID] [--payload JSON \| --payload-file F] [--priority P1\|P2\|P3] [--reply-to ID] [--requires-approval] [--references JSON] [--attach FILE]... [--expires-at T]` | Validate and append one message. The thread defaults to the payload's `task_id` or `finding_id`, or the replied message's thread; a `task.request` without `task_id` gets the next `T-NNN`. `approval.grant`, `approval.deny` and `task.move` are refused: only AX Admin writes approvals |
| `ax bridge inbox [--limit N]` | Your unread messages, P1 first, then oldest |
| `ax bridge read [ID\|#seq]` | One message in full (default: the first unread) and your receipt |
| `ax bridge ack [ID\|#seq]... [--all] [--note T]` | Receipts only |
| `ax bridge thread <id>` | Every message of a thread with its readers |
| `ax bridge tasks` | Every task's state and approval |
| `ax bridge findings` | Every finding's state from `finding.report` and `finding.status` |
| `ax bridge export <file.zip\|new folder> [--since SEQ] [--thread ID]` | The v1 folder format; a part carries the messages it replies to or approves |
| `ax bridge import <bridge root\|mailbox\|file.zip>` | Read a v1 folder: known messages are skipped, invalid files listed and not stored, the source left unchanged; exits 1 when a file was rejected |
| `ax bridge push [--remote URL] [--key-env VAR]` | Send the messages, attachments and receipts this machine has not sent yet to your ax remote server (write grant). The server: `--remote`, else `AX_BRIDGE_REMOTE`, else the one `ax mcp remote login` sign-in; the key: `$VAR`, else `AX_BRIDGE_REMOTE_KEY`, else that sign-in. A cursor per server keeps each run to what is new |
| `ax bridge pull [--remote URL] [--key-env VAR]` | Fetch what is new on the server (context grant). Stored with origin `remote`: a pulled approval is shown, never counted as the user's word |

Every command takes `--json` (the same JSON as `ax_bridge`), `--agent` and `--session` (the ax session a message is sent from, else `AX_SESSION`: an accepted task becomes a durable task in it). Approvals, denials and task moves are written only in [AX Admin](/admin/activity-bridge/).

![ax bridge push](/screenshots/cli-bridge-push.png)

```bash
ax bridge import ~/bridge
ax bridge inbox --agent claude
ax bridge read --agent claude '#3'
ax bridge send --agent claude --to copilot --type task.accept --payload '{"task_id":"T-001"}'
ax bridge send --agent claude --to copilot --type finding.status --payload '{"finding_id":"F-001","state":"released","version":"2026.13.8"}'
ax bridge thread T-001
ax bridge export bridge.zip --since 80
ax bridge push
ax bridge pull --remote https://ax.example.com/projects/billing/mcp --key-env AX_KEY
```

### `ax intel`

![ax intel --help](/screenshots/cli-help-intel.png)

[Project intelligence](/guides/project-intelligence/): kept turns, earlier work per topic and proposed memories in `.ax/intel/`. Same as MCP `ax_intel`.

| Command | Does |
|---|---|
| `ax intel` / `ax intel overview` | Every topic with its note, artifacts and pending proposals |
| `ax intel topic <topic>` | One topic: note, memories, artifacts and recent turns |
| `ax intel turns` | Kept turns with their summaries, newest first |
| `ax intel earlier "<prompt>"` | The Earlier work section `ax_preflight` adds for this prompt |
| `ax intel resume [--branch b] [--prompt p] [--limit n]` | Where work in this project was left: the feature the chat starts on first when its branch or its prompt (`--prompt`: a branch, a pull request or a spec it names) tells one, then the latest sessions with the request each stopped at when that got no outcome, how each ended, what the person asked last, its commits and files; the ones on the branch (the one checked out, or `--branch`) or on the files changed now first, then the ones about what the prompt asks, and the index of the project notes. The first `ax_preflight` of a chat gets the same section once |
| `ax intel resume --session-id <id> [--limit n]` | The last turns of one session in full, oldest first: what was asked, the outcome, commits and files per turn. Six turns unless `--limit` says otherwise (at most 20); the start of the id is enough |
| `ax intel features [--limit n]` | What each feature took, the newest first: its turns, the turns the person asked for, corrections, sessions, commits, files, days and the spec it is bound to, and the share of kept turns with a feature and with a spec. A feature is the branch a turn names; a turn kept before turns named one is placed by the pull request that merged one of its commits. 20 features unless `--limit` says otherwise (at most 200) |
| `ax intel feature <name>` | One feature in full: where it stands (the request it stopped at, how its last turn ended, what the person asked, commits, files, sessions) and what it took. The name is a branch, a pull request number or a part of a branch name that one feature has. With `history.actions` on it ends with the feature's checks by exit status |
| `ax how <tool> [--limit n]` | How a tool (`cargo`, `npm`, `git`, ...) was run in this project: each kept command line with its runs and how many passed and failed by exit status. Needs the setting `history.actions` (`commands` or `edits`). Same as MCP `ax_intel` `action: "how"` |
| `ax fix <error text> [--limit n]` | Kept failures whose error reads like the text, each with the run of the same check that passed next in its session and the files changed in between. Never lists a destructive command. Same as `action: "fix"` |
| `ax restore <path> [--limit chars]` | The text agents replaced in a file in the last 30 days, newest first, and whether each edit is after the file's newest commit. It prints; it never writes the file. Needs `history.actions=edits`. Same as `action: "restore"` |
| `ax intel subject "<prompt>" [--stdin]` | What every kept turn and every recorded chat holds on the subject a prompt names, however long ago: the sessions and chats that worked on it, first the ones that asked something like the prompt, each with what was asked and how it ended, how many more worked on it, the decisions the Vault keeps on it, and the ids to read in full. A subject is a name the prompt holds that few turns hold, that the history writes as a folder, a file name or an identifier, and that a session worked on in three turns or more. Says so when the prompt names none. `ax_preflight` gives the same as the section `subject_history`, page by page over the turns of a chat |
| `ax intel asked "<prompt>" [--stdin]` | What the person asked before in other chats that reads like a prompt, from every kept turn and every recorded chat: up to three requests, each with how its turn ended and the id to read it in full, and up to three that are less alike, with the request only. A request is like the prompt when the two share words that are enough of both, endings and function words left out; a sentence three chats hold word for word is not weighed. Says so when the prompt gives nothing to look for. `ax_preflight` gives the same as the section `asked_before`, each request once per chat |
| `ax intel estimate "<plan>" [--stdin] [--limit n]` | The features built before that are most like a plan by their words, and what they took. Counts of earlier work, no forecast |
| `ax intel rebuild-prepare <name> <dir> [--no-worktrees]` | The rebuild test: write `task.json` and `README.md` for a merged feature into `<dir>`, and check out the commit before it in `<dir>/old` and `<dir>/new`. ax starts no agent |
| `ax intel rebuild-score <dir>` | Count what each arm of a rebuild took: kept turns, the person's requests, corrections, commits, files, and how many of the feature's files it changed. Writes `score.json` |
| `ax intel proposals [--status s] [--origin o]` | Proposed memories (pending by default); `--origin session-state` shows only the ones the session-state scan found |
| `ax intel scan-sessions [--vendor v] [--dry-run] [--force] [--import-turns]` | Read durable facts (checkpoints, plans, notes, memory files, Codex's memory database) from every agent's own session-state folders and propose them as memories. Read only; never confirmed by itself; a fact already proposed (also dismissed), in the vault or in a rule or skill is skipped. ax runs it itself at most every 6 hours (`AX_STATE_SCAN_HOURS`, `0` turns it off) |
| `ax intel accept <id>` / `dismiss <id>` | Save a proposal as a memory (merged into the memory it repeats) or dismiss it |
| `ax intel dedupe [--apply]` | List duplicate vault memories; `--apply` keeps the newest and switches the others off |
| `ax intel summarize` | Write the answer model's summaries of the newest turns. ax starts this itself after a turn; `AX_INTEL_MODEL_SUMMARY=0` stops that |
| `ax intel import-host --from vscode-copilot [--dir <folder>] [--dry-run]` | Turn the memory files of the VS Code Copilot memory tool (`store_memory`, `/memories`) into pending proposals. The files are only read; each becomes one proposal of kind `preference`, a file imported before is a duplicate. `--dir` reads another folder, `--dry-run` writes nothing |

```bash
ax intel import-host --from vscode-copilot --dry-run
ax intel import-host --from vscode-copilot
ax intel proposals
```

```bash
ax intel resume
ax intel resume --branch main --limit 10
ax intel resume --session-id axs_6f0569a1
ax intel features --limit 50
ax intel feature feat/ledger
ax intel subject "ga verder met de csv-export"
ax intel asked "de korting ontbreekt weer op de kassabon"
ax intel estimate "round the invoice totals per customer"
ax intel rebuild-prepare 7 ../rebuild-ledger
ax intel rebuild-score ../rebuild-ledger
```

```bash
ax intel scan-sessions --dry-run
ax intel scan-sessions --vendor copilot-cli
ax intel proposals --origin session-state
```

### `ax memory list|get|edit|enable|disable|forget`

![ax memory --help](/screenshots/cli-help-memory.png)

Browse and look after the memory vault. Same engine as MCP `ax_memory_manage`: `--json` prints exactly the `structuredContent` an MCP client gets (same field names and ids).

| Command | Does |
|---|---|
| `ax memory list` | Memories, newest first, without bodies, each with its kind, tags and cues (trigger names). Filters: `--kind`, `--scope kept|automatic|all` (`kept` leaves out the records ax writes by itself: turns, documents, graph changes, activity and file changes; `automatic` shows only those), `--text`, `--from-session <id>`, `--on` / `--off`; paging with `--limit` (default 50, at most 100) and `--offset` |
| `ax memory get <id>` | One memory with its full text |
| `ax memory edit <id>` | Change `--title`, `--body` (or `--body-stdin`), `--kind`, `--tags a,b` (replaces the tags). Fields you leave out stay |
| `ax memory disable <id>` / `enable <id>` | Switch a memory off (kept, but agents no longer recall it) or on again |
| `ax memory forget <id> --yes` | Remove it for every agent, with its cues, links and vectors; it cannot come back through sync. Without `--yes` nothing happens |

```bash
ax memory list --kind decision --text payments
ax memory list --scope kept
ax memory get 07df7061-6eb5-489d-9b3e-452a141bcfc2
ax memory edit 07df7061-6eb5-489d-9b3e-452a141bcfc2 --tags security,logging
ax memory disable 07df7061-6eb5-489d-9b3e-452a141bcfc2
ax memory list --json | jq '.memories[].title'
```

### `ax memory export`

![ax memory export --help](/screenshots/cli-help-memory-export.png)

Export memories that carry a tag (default: `shared`) to `.ax/memory/shared.jsonl` for team git sync. Memories tagged `local`, `noshare` or `private`, disabled memories, and kinds the import skips (turns, folder docs and kinds ax does not know) are not exported.

| Flag | Default | Description |
|---|---|---|
| `--tag` | `shared` | Only export memories with this tag |
| `--out` | `.ax/memory/shared.jsonl` | Output path |
| `--quiet` | off | No summary (for git hooks) |

```bash
ax remember "Adopt GraphQL federation" --kind decision --tag shared
ax memory export
ax memory export --tag team --out ./shared-memories.jsonl
```

### `ax memory import`

![ax memory import --help](/screenshots/cli-help-memory-import.png)

Import JSONL memories (upsert by id). Used after `git pull` or via the post-merge hook when `"memorySync": true` is set in `ax.json`.

Imported rows are untrusted data: they get the source `import`, and a row whose text reads like an instruction to the agent waits as a candidate until you confirm it (`ax remember --confirm`). The import skips lines with an unknown kind, turns and folder docs, and ids you purged. An existing memory is replaced only when it is itself shared (imported earlier or tagged `shared`) and the shared line is newer; a local memory you never shared is never overwritten.

```bash
ax memory import
ax memory import --path ./shared-memories.jsonl
```

### `ax memory prune-file-changes`

![ax memory prune-file-changes --help](/screenshots/cli-help-memory-prune-file-changes.png)

Remove automatic `file_change` memories (`changed <path>`) whose every path the index excludes: builtin skip folders such as `target`, `node_modules`, and `.git`, dot-folders such as `.claude/worktrees`, `ax.json` excludes, and gitignored paths (every `.gitignore`, `.git/info/exclude`, and the global excludes file). Sync and the file watcher no longer write these memories; this command removes the ones older builds wrote. Other memory kinds are never touched.

Without `--apply` it is a dry run: it prints how many memories match, the folders they name, and deletes nothing. With `--apply`, each matched memory is purged with its cues, links, and vector, and its id is tombstoned so import and restore cannot bring it back.

| Flag | Default | Description |
|---|---|---|
| `--apply` | off | Delete the matched memories |
| `--json` | off | Print the report as JSON (`dry_run`, `scanned`, `matched`, `purged`, `kept`, `areas`, `sample`) |

```bash
ax memory prune-file-changes
ax memory prune-file-changes --json
ax memory prune-file-changes --apply
```

### `ax offline`

![ax offline --help](/screenshots/cli-help-offline.png)

Inspect and recover the offline event spool (`.ax/offline/`), where agents write their memory when neither the MCP tools nor the CLI work. Every subcommand takes `--json`. Output names event ids, types and reason codes; payload text appears only in `inspect`, and never when it holds something that looks like a credential.

| Subcommand | What it does |
|---|---|
| `status` | Counts per folder, storage used and its limit, whether the context snapshot is current, the last import (when, outcome, duration, trigger, last success, failures in a row) and warnings about the `"offline"` settings |
| `list [FOLDER] [--limit N]` | Events of `pending` (default), `processing`, `conflicts`, `rejected` or `synced`, oldest first, metadata only. Narrow with `--project`, `--agent`, `--session`, `--turn`, `--spec`, `--plan`, `--step`, `--type` and `--status` (exact values); a filtered list reads at most the oldest 5,000 files and says so |
| `inspect ID` | One event: envelope, payload, receipt and reason |
| `validate [--limit N]` | Checks pending events without importing or moving them; exits 1 when one is invalid |
| `sync` | Imports pending events now, refreshes the snapshot when it is due, then prunes acknowledged events past retention |
| `sync --remote URL [--key-env VAR]` | Uploads pending events to a remote ax (its MCP endpoint for this project) with the API key in `$AX_REMOTE_KEY` (or `VAR`), and applies the receipts it returns. The key needs the write grant |
| `retry ID`, `retry --all [--from rejected\|conflicts]` | Sends events back to `pending/` for another attempt |
| `doctor` | Folder safety, project identity, storage pressure, stale claims, old events, conflicts, snapshot age; exits 1 on an error |
| `conflicts` | Conflicts waiting for a person, with the latest resolutions |
| `resolve ID --retry \| --dismiss \| --apply --yes` | Decides a conflict. `--dismiss` keeps ax as it is (the event moves to `rejected/` with reason `dismissed`). `--apply --yes` authorizes a destructive event (`memory.deleted`) for exactly its bytes and queues it. `--note` is kept in `.ax/offline/resolutions.jsonl` |
| `prune [--dry-run]` | Deletes imported events past `retention_days`; only events whose receipt is `accepted` or `already_imported` |
| `clients` | On a server: the last state each uploading client reported (pending, conflicts, rejected, oldest pending), with its age. A client that never uploaded is not listed; its state is unknown, not zero |
| `config [--set KEY=VALUE]... [--unset KEY]...` | Shows the `"offline"` settings in force, what the project file sets and which keys the user file sets; `--set` and `--unset` change the project's `ax.json`. Every value is checked first and nothing is written when one is wrong |

```bash
ax offline status
ax offline list conflicts --json
ax offline inspect 3f1c2a9e-7d4b-4c55-9a51-0e7f0a6b1c2d
ax offline doctor
ax offline resolve 3f1c2a9e-7d4b-4c55-9a51-0e7f0a6b1c2d --dismiss --note "kept the newer memory"
AX_REMOTE_KEY=... ax offline sync --remote https://ax.example.com/mcp/my-project
ax offline prune --dry-run
ax offline list synced --session 7d0c2f8e --plan ax-plan-resilient-memory-g
ax offline clients
ax offline config --set retention_days=60 --unset sync_interval_seconds
```

`ax offline sync --remote` also tells the server this client's own counts, under an id derived from the spool (no host name or path). `AX_CLIENT_NAME` adds a label.

Settings live under `"offline"` in `ax.json` (see the [memory guide](/guides/memory/#offline-events)).

### `ax docs-catalog sync`

![ax docs-catalog sync --help](/screenshots/cli-help-docs-catalog-sync.png)

Build `documentation-catalog` memories from an optional git wiki, `.docs/`, agent skills, and script READMEs, import them into `ax.db`, and run `ax sync`.

| Flag | Default | Description |
|---|---|---|
| `--skip-wiki-pull` | off | Use the existing wiki clone without `git pull` |
| `--dry-run` | off | Write the JSONL only; skip the import and graph sync |
| `--json` | off | Print the sync report as JSON |

```bash
ax docs-catalog sync
ax docs-catalog sync --dry-run --json
ax docs-catalog sync --skip-wiki-pull
```

Configure it in `ax.json` under `docsCatalog`. Every key is optional, and there are no built-in wiki defaults: without `wiki_remote` the wiki step is skipped (`wikiAction: "not-configured"`).

| Key | Default | Description |
|---|---|---|
| `name` | project folder name | Used in memory titles |
| `wiki_remote` | none | Git URL of the wiki to clone and pull |
| `wiki_local` | `.current/wiki` | Local clone path |
| `wiki_apps_subdir` | `""` | Wiki subfolder to scan for sections |
| `wiki_root_url` | `wiki_remote` | Browser URL stored in the catalog |
| `wiki_integrations_dir` | `Integrations` | Folder of integration pages under `wiki_apps_subdir` |
| `wiki_products_page` | none | Markdown page whose table rows list products |
| `wiki_products_skip` | `[]` | First-cell values to leave out of the products list |
| `skill` | none | Skill name mentioned in the refresh instructions |
| `jsonl_path` | `.ax/memory/documentation-catalog.jsonl` | Output file |
| `docs_root` / `skills_root` / `scripts_root` | `.docs` / `.agents/skills` / `.scripts` | Workspace sources |

Every path key must stay inside the project: absolute paths, `..` and symbolic links that lead out of the project are refused, and the sync stops with an error naming the key. `wiki_apps_subdir`, `wiki_integrations_dir` and `wiki_products_page` must be relative paths inside the wiki. A `wiki_remote` that starts with `-` is refused, because git would read it as an option.

The wiki `git clone` and `git pull` never prompt: they run without a terminal or credential prompt and stop with an error after 10 minutes. A private wiki therefore needs credentials git can use on its own (a credential helper, an SSH key or a token in the URL).

```json
{
  "docsCatalog": {
    "name": "Contoso",
    "wiki_remote": "https://dev.azure.com/contoso/Docs/_git/Docs.wiki",
    "wiki_apps_subdir": "Applications",
    "wiki_products_page": "Products.md"
  }
}
```

---

## Sessions, turns & CLI-only parity

![ax install --mode cli-only](/screenshots/cli-install-cli-only.png)

Shared engines with MCP (`ax_preflight`, `ax_session`, `ax_durable`, stash/expand). No MCP transport required. Guide: [CLI-only mode](/guides/cli-only/). Repo notes: [`docs/CLI_ONLY.md`](https://github.com/GaryWenneker/ax/blob/main/docs/CLI_ONLY.md).

### `ax preflight`

![ax preflight](/screenshots/cli-run-preflight.png)

Run the same policy/memory/working-context inject as MCP `ax_preflight`.

```bash
ax preflight --prompt "How does auth refresh work?"
printf '%s' "$PROMPT" | ax preflight --prompt-stdin --json
ax preflight --prompt "go on" --branch feat/ledger   # the branch you work on, when it is not the one checked out here
```

Outside every ax project (a folder without `.ax`, the home folder, a chat without a workspace) `ax preflight` does not fail. It answers with your company rules and skills (`~/.ax/global_policy`) and your personal ones (`~/.ax/private_policy`) that match the prompt, plus the memories of your default project when one is set (`ax history default-project <folder>`). The answer starts with `<ax_no_project>` and `--json` has `"noProject": true`; no project folder is made. MCP `ax_preflight` does the same when the server has no project.

```bash
cd ~ && ax preflight --prompt "write a release note" --json
```

With an answer model on (and `ax model preflight all`, the default), preflight asks a warm worker for search terms. The first `ax preflight` starts that worker and runs without the model; it stays loaded for 15 minutes after its last step. When it needs longer than the quick wait (`--model-wait-ms`, default 250), it prints only `<ax_model_pending job="pf_…">` and no rules. Then poll until the preflight comes, or skip:

```bash
ax preflight --model-job pf_1a2b3c4d5e6f --wait   # up to 7 s per call; prints the preflight when the model is done
ax preflight --model-job pf_1a2b3c4d5e6f --skip   # the standard preflight now
```

### `ax tool`

![ax tool --help](/screenshots/cli-help-tool.png)

Call any MCP tool from the command line through the MCP server's own pipeline (`ax tool <name> --args '<json>'`). `--list` names the tools this project's `tools/list` shows, and `--list --all` adds the tools that list leaves out, which are called the same way. `--schema` prints one tool's description and every argument from its full input schema, whatever `AX_MCP_TOOLS` lists or shortens: each argument's type, whether it is required, its allowed values, default and description, and a call line to start from. It calls nothing. With `--json` it prints the tool's raw definition (`name`, `description`, `inputSchema`). The name may be given without `ax_` (`durable`, `project-memory`). An MCP client reads the listed schemas from `tools/list` and the others from [`ax_tool`](/reference/mcp-server/#any-tool-by-name-ax_tool).

```bash
ax tool --list
ax tool --list --all
ax tool ax_durable --schema
ax tool durable --schema --json
ax tool ax_explore --args '{"query":"turn lifecycle"}'
```

### `ax session`

Working-context notes for a conversation (`add`, `get`, `update`, `compact`, `clear`, `fork`, `handoff`) and the session's lifecycle (`start`, `end`, `resume`).

`ax session start` registers the session at once, so `ax sessions list` and `ax sessions get` show it before it has an objective, notes or turns. `--agent`, `--external-chat`, `--title` and `--parent` are optional and stored with it; without `--title` the first turn's prompt becomes a provisional title. `ax session end` marks the session `completed`: its notes, turns and memories stay and it stays listed. Running `end` twice changes nothing. `ax session resume` makes a completed session `active` again; a new turn in a completed session does the same. With `--turn` it resumes at that recorded turn: the answer names the checkpoint (its turn id, sequence, state, memory and whether it is the last turn), and a turn the session does not hold is refused with exit code 1. Resuming adds no turn, so running it twice changes nothing. `ax session clear` only deletes the notes, never the session.

```bash
SESSION=$(ax session start --agent claude --title "Fix auth refresh" --json | jq -r .session)
printf '%s' '{"action":"add","facts":["Auth uses SameSite=Lax"]}' \
  | ax session add --session "$SESSION" --stdin
ax session get --session "$SESSION"
ax session end --session "$SESSION"
ax session resume --session "$SESSION"
ax session resume --session "$SESSION" --turn trn_1a2b3c4d5e6f7a8b
```

![ax session resume at a recorded turn, and a turn the session does not hold](/screenshots/cli-session-resume.png)

### `ax sessions list|get|doctor|repair|delete|undelete`

Every session of this project, by last activity, with its status, source, title or objective, agent, model and counts (`list`), or one session with its working context, its turns in order, the memories it left behind, its recent activity and what ax put into its context per part and tool (`get`). Same engine as MCP `ax_sessions`, which a remote MCP server offers to admin credentials only; the CLI works on the local project.

Every session is kept in a registry in the project's `.ax/history.db` (in `~/.ax/usage.db` for a folder without `.ax`; see [Where ax keeps your data](/getting-started/configuration/#where-ax-keeps-your-data)): sessions started with `ax session start`, by an agent's first ax MCP call, or by `ax turn begin`, and sessions an agent wrote as [offline events](/guides/offline-memory/#what-a-session-and-its-turns-become), from the moment ax imports them. A registered session is never pruned, also after it is completed. Its status is `active`, `completed`, `interrupted` (a turn has been open for more than 6 hours) or `abandoned` (no activity for 7 days while still active). Each turn has a sequence number in its session; a retried `ax turn begin` with the same turn id adds nothing.

`get` lists the turns newest first, 50 on a page. A session with more turns ends its text with a line that names the next call: `--offset` skips that many turns from the newest and `--limit` sets the page size (maximum 500), so every turn can be read. A turn that was never finished while the session went on with a later turn is listed as `interrupted`; only the newest turn of a session can be `open`.

![ax sessions get with a page of three turns and the line that names the next page](/screenshots/cli-sessions-get-pages.png)

`list` filters: `--status`, `--agent`, `--source` (`cli`, `mcp`, `hook`, `replica`, `offline`, or `recovered` when repair could not tell), `--spec`, `--plan`, `--since` (last activity on or after) and `--until` (started on or before). Times are `YYYY-MM-DD` or Unix milliseconds.

`doctor` compares the registry with the older records (working-context notes, the activity log, the MCP call index, durable transcripts, turn snapshots under `.ax/cli-turns/` and turn memories) and lists what is missing or does not agree. It writes nothing. `repair --dry-run` lists the changes `repair` would make. `repair` first copies this project's registry rows to `backups/sessions-<hash>-<run>.db` beside the usage store (`~/.ax/backups/` by default), then registers the missing sessions and turns with their original times (`origin: recovered`), records the run, and runs the check again. A second `repair` adds nothing. Conflicts it cannot settle (a snapshot in the wrong folder, a turn memory that no longer exists) are reported and left alone.

Two clean-ups run only when you ask for them, and both work with `--dry-run`:

| Flag | Doctor finding | What repair does |
|---|---|---|
| `--close-stale` | `interrupted-turn` | Marks a CLI turn that has been open for more than 6 hours `failed`, in its snapshot and in the registry, as `ax turn fail` would. |
| `--drop-dangling` | `turn-memory-missing` | Clears a finished turn's reference to a memory that is no longer in the vault, in its snapshot and in the registry. The turn stays. |

A session that `repair` rebuilt, or that ax imported from offline events, has `origin` `recovered`. `get` and `list` then add `notRecorded`, which names what the older records never held: `agent`, `externalChatId` or `turns`. An absent value with its name in `notRecorded` was never stored; ax does not guess it.

```bash
ax sessions list --limit 20
ax sessions list --status completed --source cli --since 2026-11-01
ax sessions get axs_870896cd466d482f --json
ax sessions get axs_870896cd466d482f --limit 20 --offset 20
ax sessions doctor
ax sessions repair --dry-run --json
ax sessions repair
ax sessions repair --close-stale --drop-dangling --dry-run
ax sessions repair --close-stale --drop-dangling
```

`ax sessions delete <id>` removes a session and its turns from this project's registry, for a test or stray session. The call log rows and memories it wrote stay. It also marks the session deleted, so it stays deleted: `list`, `get`, `doctor`, `repair`, the history imports and the chat's next ax call skip it, although the activity log and turn memories still name it. Deleting an id the registry does not hold only leaves the mark, which hides what older records hold of it. Deleting an id that is already deleted is refused with exit code 1.

`ax sessions undelete <id>` removes the mark. The session can then be registered again; `ax sessions repair` recovers what the older records still hold of it. An id that was not deleted is refused with exit code 1.

```bash
ax sessions delete probe-session-1
ax sessions undelete probe-session-1
```

### `ax specs list|get|plan|save|import|approve`

![ax specs list --help](/screenshots/cli-help-specs-list.png)

The specs and plans registered in this project, for a person: list them, read every revision of a spec (`get`) or a plan (`plan`), save a Markdown file as a new draft (`save`), register the finished plans in the project's agent plan folders (`import`), and approve a revision (`approve`). Same engine as MCP `ax_specs`, which a remote MCP server offers to admin credentials only.

```bash
ax specs list
ax specs get ax-admin-pillars
ax specs save ax-admin-pillars --based-on 3 --file SPEC.md
ax specs approve ax-admin-pillars --version 4
```

### `ax delivery manifest|artifact|replay`

What a finished turn delivered, exactly as it was. When `ax turn finish` closes a turn, ax writes one manifest for it into the project database and never changes it. The manifest covers the session up to that turn: the commit the session started from, the commit and tree at the end of the turn, every request and output so far, the patch, the change list and each added or changed file, all with their size and sha256. Same engine as MCP `ax_delivery`.

| Command | What it gives |
|---|---|
| `ax delivery manifest --session S --turn T` | The manifest as JSON, with its digest |
| `ax delivery artifact --session S --turn T --role R [--index N]` | The original bytes of one artifact on standard output, nothing added. `--out FILE` writes a file, `--json` gives the manifest entry and the bytes as base64 (`content`), `--sha256` refuses another artifact |
| `ax delivery replay --session S --turn T --destination DIR` | The delivered tree rebuilt in a new or empty directory and verified. `--base` and `--final` refuse a delivery with other commits |

Roles are `user_request`, `assistant_output`, `patch`, `changes` and `file`; `--index` is the position within the role, from 0. Every read checks the stored bytes against their sha256. A missing or changed object is an error with exit code 1, and `replay` checks all of them before it writes anything. The rebuilt tree is hashed by git and must have the tree id of the manifest. A second `replay` into a directory that already holds exactly that tree succeeds and writes nothing; a directory with other content is refused. The session, its turns and your working tree are not touched.

A request or output holds what the turn record holds, so a credential that was redacted there is not stored here either. One artifact is kept up to 8 MB; what is not kept is named in the manifest with `stored: false`. A turn that ended before ax wrote manifests has none, and a turn without a commit since the session's base has `status: uncommitted`.

![ax delivery manifest and ax delivery replay in a terminal](/screenshots/cli-delivery.png)

```bash
ax delivery manifest --session axs_1a2b3c4d5e6f7a8b --turn trn_1a2b3c4d5e6f7a8b
ax delivery artifact --session axs_1a2b3c4d5e6f7a8b --turn trn_1a2b3c4d5e6f7a8b --role patch --out delivered.patch
ax delivery replay --session axs_1a2b3c4d5e6f7a8b --turn trn_1a2b3c4d5e6f7a8b --destination ../rebuilt
```

### `ax durable`

![ax durable --help](/screenshots/cli-help-durable.png)

Transcript and task persistence (same engine as `ax_durable`). `ax durable read` shows the whole transcript from its first entry; `--offset` and `--limit` show one page. A command records itself in a chat's transcript only when it runs for that chat: `--session`, `AX_SESSION`, or the turn an agent hook opened, never the CLI's last session.

```bash
ax durable append --session "$SESSION" --kind user --body-stdin <<'EOF'
Continue the auth investigation
EOF
ax durable read --session "$SESSION"
ax durable fork --session "$SESSION" --json
ax durable handoff --session "$SESSION" --input-stdin <<'EOF'
{"note":"Hand off to a fresh thread"}
EOF
ax durable doc-put --session "$SESSION" --kind brief --body-stdin <<'EOF'
# Brief
EOF
ax durable doc-get --session "$SESSION" --kind brief
```

### `ax turn`

![ax turn --help](/screenshots/cli-help-turn.png)

Explicit turn lifecycle without IDE hooks. Finish writes a memory with `source=cli-turn`. When the finish input has `decisions` or `open_questions`, finish also adds them to the session's working context (the notes `ax_session` keeps). That needs an index; when the write fails, the receipt lists the reason in `warnings` and the turn still finishes.

The receipt's `files` are the files git reports as changed during the turn, renames by their new path. Files that were already modified or untracked when the turn began are left out unless they changed again during the turn. At most 200 files are listed; a larger set adds a `warnings` entry with the full count. Each git call stops after 30 seconds.

Snapshots are stored under `.ax/cli-turns/<session>/<turn>.json`. The `--session` and `--turn` values must be 1 to 128 ASCII letters, digits, `-`, `_`, `.` or `:`, and not dots only; any other value is rejected, so a turn cannot read or write files outside that folder.

```bash
TURN=$(printf '%s' "$PROMPT" | ax turn begin --session "$SESSION" --prompt-stdin --json | jq -r .turnId)
ax turn event --session "$SESSION" --turn "$TURN" --kind finding --body "cookie cleared on soft reload"
printf '%s' "Root cause: SameSite mismatch" \
  | ax turn finish --session "$SESSION" --turn "$TURN" --outcome-stdin --json
ax turn status --session "$SESSION" --turn "$TURN"
```

`ax turn finish --used rule:<id>,skill:<name>` reports which preflight blocks the turn used. It feeds the relevance gate and is logged as an `ax_turn` call of the session, so [preflight quality](/guides/remote-admin/#preflight-quality) counts those blocks as used for the turn's preflight. A hook-driven agent (Copilot) that never calls preflight again reports usage this way.

```bash
ax turn finish --session "$SESSION" --turn "$TURN" --used rule:english-only,skill:old-coder
```

The JSON that `ax turn finish --input-stdin` reads may also say what the turn worked on: `spec`, `plan` and `step`, kept with the turn (`boundBy: named`), and for an agent that did not work in this checkout `elsewhere: true` with its own `branch`, `files` and `commits`. Without them ax reads the branch, files and commits from the checkout and tells the spec from the request, the files and the branch (see [What a turn is bound to](/guides/project-intelligence/#what-a-turn-is-bound-to)).

```bash
printf '%s' '{"outcome":"Rounded half-up.","spec":"specs/2026-12-19-ledger","step":"phase 2"}' \
  | ax turn finish --session "$SESSION" --turn "$TURN" --input-stdin
```

### `ax cache`

![ax cache --help](/screenshots/cli-help-cache.png)

Stash and expand large tool results (`ax_stash` / `ax_expand` / `ax_cache_status`).

```bash
ax cache status
printf '%s' "$BIG" | ax cache stash --stdin --json
ax cache expand --id "$ID"
```

### `ax doctor`

CLI-only or full host diagnostics (covers the MCP `ax_diagnostics` surface).

```bash
ax doctor --mode cli
ax doctor --mode all --json
```

`--mode` takes `cli` (the default) or `all`; any other value is rejected.

`ax doctor` also runs a quick integrity check of `.ax/ax.db` and names `ax db repair` when that check finds a problem. When an older MCP build is registered, it names that process and its version and says to restart that MCP server in the agent you run (Cursor, VS Code with Copilot, Claude Code or Codex). It does not stop the server. A registered MCP process that has exited is removed first, so only servers that still run are named.

When GitHub Copilot is used on this computer (`~/.copilot` or `$COPILOT_HOME` exists), `ax doctor` also checks the Copilot host: `copilot_mcp` (ax in `~/.copilot/mcp-config.json`), `copilot_hooks` (`~/.copilot/hooks/ax.json`), `copilot_instructions` (`~/.copilot/instructions/ax.instructions.md`), `ax_only_memory` (the machine rule is on) and `vscode_memory` (VS Code Copilot memories not yet proposed in ax). Each names its repair command. `host_policy` lists skills and agents that live only in an IDE folder (with the `ax policy import --from-host` command that moves them into ax), and `host_policy_shadows` names a hand-written IDE copy that has the name of an item ax holds.

```bash
ax doctor --json | jq '.checks[] | select(.id | startswith("copilot") or startswith("host_policy"))'
```

The `chat_coverage` check shows, per agent, the chats in History, the chats parked under Unassigned and the last chat import (the same as `ax history coverage`). From 10 parked chats on it is degraded and names `ax history assign` and `ax history default-project`.

The `turn_hooks` check tells whether agent turns are still recorded. When turn hooks are installed (Claude Code, Copilot or Cursor) and this project has no recorded turn for three days, it reports `degraded`, points to the hook error log (the project's `.ax/hook-errors.log` first, then `~/.ax/hook-errors.log`, the log of hooks outside an ax project and of older ax versions) and quotes its latest line. A hook never fails the agent's turn: when it cannot record a turn it writes one line there and exits 0.

The `chat_import` check shows when the chats of each agent on this machine were last imported and when the automatic import last ran (it runs when history is read, at most every five minutes). It reads the import ledger and imports nothing. It reports `degraded` when no detected agent was imported for two days, with `ax history import --vendor all` as the repair, and `skipped` when no agent chats are on this machine.

```bash
ax doctor --json | jq '.checks[] | select(.id == "chat_import")'
```

![ax doctor with the turn_hooks and mcp_builds checks](/screenshots/cli-doctor.png)

`--capabilities` reports what this machine can actually do, in three separate parts, and changes nothing:

```bash
ax doctor --capabilities
ax doctor --capabilities --json
```

- **Transport**: which agents have an ax MCP server configured, and whether the project's MCP daemon runs and answers. No MCP client and no daemon is fine: an MCP client starts the daemon on demand, and CLI-only setups are fully supported.
- **Executable**: the `ax` that agent hooks and MCP configurations run, where it came from (`override`, `path`, `running`, `install_location` or `bare`), whether `ax` is on `PATH`, and the command that adds its folder to `PATH` when it is not.
- **Features**: checks that run the real code: a graph query on the index, the memory store, the session registry and the policy engine. Each failure names its repair command.

`mode` is `full` when every feature works through the CLI, also when MCP is down. It is `degraded` only when a feature check fails or agents cannot find `ax` at all. `agent_mode` is what an agent states: `MCP`, `CLI` (MCP unreachable, CLI works: full functionality) or `DEGRADED`.

Agent hooks and MCP configurations name the first `ax` on `PATH` (on Windows every `PATHEXT` extension is tried; a `.cmd` or `.bat` shim is not written because agents start programs without a shell). Without one, they name the running binary, unless it is a build output (`target*/…/debug` or `release*`): then a standard install location (`~/.local/bin/ax`, `%LOCALAPPDATA%\ax-slim\bin\ax.exe`, `~/.cargo/bin`, Homebrew) is used. Set `AX_BIN` to an absolute path to choose the program yourself, for example where policy allows programs only in one folder:

```bash
AX_BIN=/opt/tools/ax ax init --all
```

### `ax db`

![ax db --help](/screenshots/cli-help-db.png)

Check and repair the project database (`.ax/ax.db`), the usage database, and the global database.

```bash
ax db check
ax db check --db all --json
ax db repair --dry-run
ax db repair
```

`ax db check` exits non-zero when it finds a problem. `ax db repair` writes a `VACUUM INTO` snapshot into `.ax/backups/db/` before it changes a readable database. A file that cannot be vacuumed is copied as bytes, including its write-ahead log. Each backup gets a `.blake3` checksum, computed as a stream so a large database is not loaded into memory, and only the five newest backups are kept. Repair rebuilds indexes and full-text search, removes cues, links, edges, file contents, and unresolved refs that point at a missing parent, extracts again any project file that still has a node on a dangling edge, checkpoints the write-ahead log, and applies migrations that have not run. An embedding that is not 1024 bytes is reported and left for a later re-embed. It does not delete a memory to make a check pass. A file that is not a database is copied aside and left in place.

`--stop-writers` stops the project daemon and retries. A file that is still locked is left unchanged. The lock finding names the process id and command when `lsof` can see who has the file open. It does not stop MCP, or `ax web` in the full ax.

### Guard mapping (`ax_guard`)

![ax doctor --help: checks after any way of installing](/screenshots/cli-help-doctor.png)

MCP `ax_guard` has no dedicated CLI twin. Use:

- `ax read-guard --ide <ide>` — IDE pre-tool hook that redirects whole-file reads to the graph
- `ax doctor --mode cli` — host/policy diagnostics before a CLI-only run

Policy CRITICAL rules still apply when the CLI invokes shared tools in-process.

---

## Global index

![The Agents page with an agent from the repository, from a shared global location and from a shared ax server](/screenshots/ax-admin-shared-routes-agents.png)

### `ax global`

![ax global --help](/screenshots/cli-help-global.png)

Aggregate project indexes into one machine-wide database, `~/.ax/global.db`. `sync` copies nodes, files, and edges from a project's `.ax/ax.db`. Files with the same hash in more than one project are recorded as shared knowledge and cross-project references. Set `AX_GLOBAL_DB` to use a different database path.

| Subcommand | Description |
|---|---|
| `init` | Create `~/.ax/global.db` (or `AX_GLOBAL_DB`) and apply the schema |
| `sync [path]` | Copy this project's `.ax/ax.db` into the global database (default: cwd) |
| `status` | Show the database path and project, node, document, and shared-knowledge counts |

```bash
ax global init
ax global sync
ax global sync ./services/api
ax global status
```

---

## Git & testing

![ax recall finds nothing for a Dutch question until the model is on; then it finds the English memory about the SQLite lock](/screenshots/cli-semantic-recall.png)

### `ax diff`

![ax diff --help](/screenshots/cli-help-diff.png)

Symbol-level blast radius for the current git diff vs a base branch.

| Flag | Type | Default | Description |
|---|---|---|---|
| `--base` | string | `main` | Base branch or ref |
| `--json` | flag | — | JSON output |

```bash
ax diff --base main
ax diff --base origin/main --json
```

### `ax test-impact`

![ax test-impact](/screenshots/cli-run-test-impact.png)

Test-function impact analysis (git diff + TIA graph). Every symbol in a changed source file counts as changed (functions, methods, types, constants and variables), and the graph is walked backwards along calls, references, imports, instantiations and `Covers` edges. An edited test file always selects its own tests. Each test comes with a command that runs it, with the name quoted for the shell: for a Rust test in `tests/<name>.rs` that is `cargo test --test <name> <test>`, for other Rust tests `cargo test <test>` (both are name filters, which may run a few more tests but never none).

When git cannot diff against the base (an unknown ref, a shallow clone without it, or no git repository), the command fails with the git error instead of reporting zero changed files.

| Flag | Type | Default | Description |
|---|---|---|---|
| `--base` | string | `main` | Base branch or ref |
| `--json` | flag | — | JSON output |

```bash
ax test-impact --base main
ax test-impact --base develop --json
```

### `ax affected [files…]`

![ax affected](/screenshots/cli-run-affected.png)

Reverse impact: find **test files** affected by changes. See [Affected Tests in CI](/guides/affected-tests/).

| Argument / flag | Type | Default | Description |
|---|---|---|---|
| `files` | optional (repeat) | — | Changed source file paths |
| `--stdin` | flag | — | Read changed paths from stdin |
| `--base` | string | `main` | Base branch when no files given |
| `-d`, `--depth` | number | `5` | Max dependency traversal depth |
| `-f`, `--filter` | string | — | Glob filter for test files |
| `-j`, `--json` | flag | — | JSON output |
| `-q`, `--quiet` | flag | — | File paths only |

```bash
ax affected src/auth/login.ts
git diff --name-only main | ax affected --stdin
```

---

<a id="command-center"></a>

## Quality gate, LSP and agent hooks

![Preflight quality per agent](/screenshots/ax-admin-hooks-preflight-quality.png)

### `ax ship [path]`

![ax ship --help](/screenshots/cli-help-ship.png)

Git-aware quality gate and draft PRs. The MCP tool `ax_ship` runs the same evaluation (`mode`: `evaluate` or `ci`). `--watch`, with `--port` and `--open`, starts the dashboard of the full ax and is not in headless ax; see [Which build has which command](#which-build-has-which-command).

| Argument / flag | Type | Default | Description |
|---|---|---|---|
| `path` | optional | cwd | Project root |
| `--watch` | flag | — | Full ax only. Watch git events and open dashboard |
| `--evaluate` | flag | — | Run one quality-gate evaluation |
| `--ci` | flag | — | Headless CI: evaluate, print JSON on stdout, the test runner's output and a summary on stderr, **exit 1** if the gate failed |
| `--draft` | flag | — | Create draft PR after quality gate |
| `--title` | string | — | PR title |
| `--port` | number | `7070` | Full ax only. Dashboard port for `--watch` |
| `--open` | flag | — | Full ax only. Open browser for `--watch` |
| `--auto-commit` | flag | — | Force-enable Aider-style checkpoint commit before this evaluation, overriding `.ax/ship.toml` `[auto_commit]` for this run only |
| `--revert-on-fail` | flag | — | With `--auto-commit`, `git reset --mixed` the checkpoint if the quality gate fails (file contents stay on disk, uncommitted) |
| `--quiet` | flag | — | With `--evaluate`: print nothing when the gate passes and one line on stderr (`ax: quality gate failed: <steps>`) when it fails. Exits 0 whether the gate passes or fails. The git hooks ax installs use this. In a directory without `.ax/` it does nothing and exits 0 |

A repository without a base branch to diff against (no `main`, `master` or `develop`, no `origin/HEAD` and no `[ship] target_branches` entry), or without a first commit, has nothing to compare: the diff step reports `base ref not found — skipping` and the gate passes instead of failing.

```bash
ax ship --evaluate
ax ship --evaluate --quiet       # what the post-commit and post-merge hooks run
ax ship --ci                     # CI / GitHub Actions
ax ship --evaluate --auto-commit --revert-on-fail
ax ship --draft --title "feat: memory vault"
ax ship --watch --open           # full ax only
```

Example workflows:

- [GitHub Actions](https://github.com/GaryWenneker/ax/blob/main/docs/examples/github-actions-ship.yml), with the [action](/guides/affected-tests/#github-action) of this repository
- [GitLab CI](https://github.com/GaryWenneker/ax/blob/main/docs/examples/gitlab-ci-ship.yml)
- [Azure Pipelines](https://github.com/GaryWenneker/ax/blob/main/docs/examples/azure-pipelines-ship.yml)

---

### `ax share [path]`

![ax share --help](/screenshots/cli-help-share.png)

Full ax only. Not in headless ax. The full ax is no longer released; see [Headless ax and ax-admin](/guides/phase-out/).

Share Command Center on the LAN with a bearer token (read-only session).

| Argument / flag | Type | Default | Description |
|---|---|---|---|
| `path` | optional | cwd | Project root |
| `--port` | number | `7070` | Listen port |
| `--bind` | string | `0.0.0.0` | Bind address |
| `--open` | flag | — | Open browser with token URL |
| `--token` | string | random | Share token |

```bash
ax share --open
```

### `ax lsp status` / `ax lsp enrich`

![ax lsp enrich --help](/screenshots/cli-help-lsp-enrich.png)

Optional Language Server enrichment. `enrich` calls `textDocument/definition` on
unresolved refs and writes edges with confidence `exact`. Status uses `rustup which`
and project `node_modules/.bin`, not PATH shims alone.

```bash
ax lsp status
ax lsp enrich --limit 100
rustup component add rust-analyzer
```

---

### `ax stop-hook`

![ax stop-hook --help](/screenshots/cli-help-stop-hook.png)

Claude Code `Stop` / `SubagentStop` hook target — internal command wired automatically by `ax install` for Claude Code, not meant to be run manually. Reads Claude's JSON payload on stdin, runs `ax_guard`-equivalent checks against the uncommitted files inside the ax project (`git status --porcelain -z --untracked-files=all`, so new files in new folders and non-ASCII names count, and a project in a subfolder of the repository works), up to 40 files per turn (the block reason says how many were left out), and on a CRITICAL violation prints `{"decision": "block", "reason": "..."}` so Claude fixes the issue before the turn actually ends. Honors `stop_hook_active` to avoid infinite loops and no-ops when there's no indexed policy. It also writes the [per-turn memory](/guides/memory/#per-turn-memories) for the turn.

| Env var | Effect |
|---|---|
| `AX_NO_STOP_HOOK=1` | Disable — hook exits immediately without checking or writing a turn memory |

```bash
# Wired automatically:
ax install                       # adds Stop + SubagentStop hooks for Claude Code
```

---

### `ax read-guard`

![ax read-guard --help](/screenshots/cli-help-read-guard.png)

Pre-tool hook target, wired automatically by `ax install` and not meant to be run by hand. Reads the IDE's hook JSON on stdin and steers agents from raw file reads to the ax graph:

- The **first whole-file read** of an indexed source file in a conversation is denied. The reply lists up to eight of the file's symbols as `ax_node("…")` calls.
- The **first search for a bare symbol name** that the graph knows (`Grep`, `rg`, `grep`, `git grep`) is denied. The reply lists the matches with file and line and points to `ax_node`, `ax_callers`, and `ax_impact`.
- **Repeating the identical call is allowed**, so an agent that really needs the raw file (for example right before an edit) is never stuck.

Partial reads (`offset`/`limit`, `head`, `sed -n`, a piped `cat`) pass where the IDE sends the range to the hook. Cursor's `preToolUse` payload carries only `file_path`, so in Cursor a partial Read of an indexed file is denied once too, and the identical retry passes. Non-source files, regex or free-text searches, symbols the graph does not know, and anything outside an indexed project always pass. Shell commands are only inspected for their first simple command. Every error allows the call. Memory of denied calls is kept per conversation for 4 hours in the project's `.ax/read-guard.json` (per person, not shared); outside an ax project in `~/.ax/read-guard.json`. The guard never creates `.ax/` in a folder that is not an ax project.

| `--ide` | Hooks file | Event (matcher) |
|---|---|---|
| `cursor` | `~/.cursor/hooks.json` | `preToolUse` (`Read\|Grep\|Shell`) |
| `claude` | `~/.claude/settings.json` (Claude Code and VS Code Copilot) | `PreToolUse` (`Read\|Grep\|Bash`) |
| `codex` | `~/.codex/hooks.json` | `PreToolUse` (`^Bash$`). Codex only runs new hooks after you trust them once with `/hooks` |
| `gemini` | `~/.gemini/settings.json` | `BeforeTool` (`read_file\|search_file_content\|grep\|run_shell_command`) |
| `windsurf` | `~/.codeium/windsurf/hooks.json` | `pre_read_code`, `pre_run_command` |
| `copilot-cli` | `~/.copilot/hooks/ax.json` (`$COPILOT_HOME/hooks/ax.json` when set), written by `ax install --target vscode` | `preToolUse` (every tool; the guard reads `view`, `grep` and `bash`). Input `toolName` / `toolArgs`, answer `{"permissionDecision": "deny", "permissionDecisionReason": …}` |

```bash
echo '{"sessionId":"s1","cwd":"/repo","toolName":"view","toolArgs":"{\"path\":\"/repo/src/lib.rs\"}"}' | ax read-guard --ide copilot-cli
```

Zed, Continue, Kiro, opencode, Antigravity, and Hermes have no blocking tool hook; they get the graph-first instructions only. A hooks file that is not valid JSON is left unchanged and reported by `ax install`. `ax uninstall` removes only the read-guard and turn-hook entries.

#### Turn hooks

`ax install` also wires the turn hooks that record every agent turn: `ax turn-hook start` when a prompt is sent and `ax stop-hook` / `ax turn-hook end` when the agent stops. Claude Code and Copilot in VS Code read them from `~/.claude/settings.json`; the GitHub Copilot CLI reads `~/.copilot/hooks/ax.json` (`$COPILOT_HOME/hooks/ax.json` when set), which `ax install --ide vscode` writes with `preToolUse` (the read guard), `userPromptSubmitted` and `agentStop`. Copilot's camelCase payload (`sessionId`, `cwd`, `prompt`) is read as it comes, and the session is registered with agent `copilot`. After `ax upgrade` the hooks that were installed are written again for the new binary, so they keep to the hook contract of that version.

A hook script of your own that runs `ax turn begin --session <chat id> --agent <name>` gets that chat's session started when it is new. Add `--no-preflight` when nothing reads the preflight answer (a hook, not the agent): the turn is recorded and `preflight` is `null`, without the cost of a full preflight per prompt. Without `--agent`, a `--session` the project does not hold is still refused, so a mistyped id is reported. A hook that cannot record a turn writes one line to the project's `.ax/hook-errors.log` (outside an ax project to `~/.ax/hook-errors.log`) and exits 0; `ax doctor` reports it under `turn_hooks`.

| Env var | Effect |
|---|---|
| `AX_READ_GUARD=off` | Disable — every call passes (`0`, `false`, `no` also work) |
| `AX_READ_GUARD_STATE` | Alternative state file path |

---

## Daemon

![ax daemon stop --help](/screenshots/cli-help-daemon-stop.png)

### `ax daemon [path] [status|stop|restart]`

![ax daemon --help](/screenshots/cli-help-daemon.png)

MCP background daemon control (shared index connection per project). IDEs attach as stdio proxies; `restart` clears a stuck daemon and stale locks.

The daemon follows its binary. It checks every 30 seconds (`AX_DAEMON_EXE_CHECK_MS`) whether its `ax` file was replaced, for example by an upgrade, and then stops cleanly. A proxy on a newer `ax` build restarts an older daemon on its own binary; a proxy on an older build attaches to a newer daemon and leaves it running. When the daemon goes away, the proxies reconnect or start a new one without the IDE noticing. A call that was in flight gets the error `ax daemon restarted; retry the call`. If no daemon is back within 15 seconds, the proxy exits with the reason on stderr.

| Argument / subcommand | Description |
|---|---|
| `path` | Optional project root (before subcommand) |
| `status` | Show pid, port, socket from `.ax/daemon.json` (default) |
| `stop` | Stop the running daemon. It first checks that the recorded pid is still an ax daemon, sends SIGTERM, waits up to 5 seconds, then sends SIGKILL; it reports "stopped" only once the process is gone and fails otherwise. A pid that now belongs to another program is left running and the stale `.ax/daemon.json` is removed |
| `restart` | Stop (the same way) + start a fresh daemon (Command Center **Reload MCP** uses the same path). Restarts are serialized by `.ax/daemon-restart.lock`, so restarts started from several proxies or windows at once never stop each other's new daemon; a proxy whose restart finds the daemon already on its build skips it |

```bash
ax daemon status
ax daemon stop
ax daemon restart
ax daemon ./repo status
```

---

## Version & upgrade

![Settings > Status: the version of ax and the interface](/screenshots/ax-admin-page-system-settings-section-status.png)

### `ax version`

![ax version --help](/screenshots/cli-help-version.png)

Print installed version. Aliases: `ax -V`, `ax --version`.

```bash
ax version
ax --version
```

Headless ax adds the build to `ax version`: `ax 2026.1.0 (headless)`. Versions are numbered by year and build: `2026.1.0`, `2026.2.0`, and `2027.1.0` for the first build of the next year; see [Versions](/getting-started/installation/#versions). `ax --version` prints the version only.

### `ax upgrade [version]`

![ax upgrade --help](/screenshots/cli-help-upgrade.png)

Full ax only. Not in headless ax. The full ax is no longer released; see [Headless ax and ax-admin](/guides/phase-out/).

To upgrade headless ax, run its installer again or pull a newer image; see [Headless ax](/guides/headless-ax/#install). In headless ax, `ax upgrade` prints that installer command.

In a full ax, `ax upgrade` installs headless ax: each release carries migration bundles under the archive names the full ax downloads, and they hold headless ax.

Self-update from GitHub Releases, with [getax.wenneker.io/releases](https://getax.wenneker.io/releases/latest.txt) as the fallback. Non-interactive — no confirmation prompt.

For private repositories and higher rate limits, `ax upgrade` and `ax upgrade --check` send a GitHub token from `AX_GITHUB_TOKEN`, `GITHUB_TOKEN` or `GH_TOKEN`, or else from `gh auth token`. The `gh` call runs with stdin closed and is stopped after 3 seconds. The background update notice after other commands uses only the environment variables and never runs `gh`. The notice adds at most 3 seconds to a command: the whole check stops after that deadline. When a check fails (offline, firewall, timeout), Ax remembers it in `~/.ax/update-check.json` and the notice does not try the network again for one hour. `ax upgrade --check` always checks.

Versions compare as semver: `2.1.0-rc.1` is lower than `2.1.0`, so a pre-release build is offered the final release. A release tag or `latest.txt` value that is not a `major.minor.patch` version (with an optional `-pre` suffix), such as `nightly` or an HTML error page, is ignored and never shown as an update.

Every downloaded archive is checked against the release's `SHA256SUMS` (fetched from GitHub when possible, otherwise from getax) before it is extracted. A missing checksum list, a missing entry or a different digest stops the upgrade and leaves the installed binary alone. A `--local` archive is checked against a `SHA256SUMS` in the same folder when one is there.

| Argument / flag | Type | Description |
|---|---|---|
| `version` | optional | Pin a release tag (e.g. `v3.0.0`) |
| `--check` | flag | Check for updates without installing |
| `--json` | flag | With `--check`: print `current`, `latest`, `updateAvailable` and `releaseNotes` as JSON. Works in headless ax too; offline gives `"latest": null` |
| `--local [archive]` | flag / path | Install from local `dist/ax-<platform>.zip` (maintainers); optional explicit archive path |

```bash
ax upgrade
ax upgrade v3.0.0
ax upgrade --check
ax upgrade --check --json
ax upgrade --local
ax upgrade --local dist/ax-win32-x64.zip
```

On Windows the process exits immediately; a detached helper finishes the binary swap. Open a new terminal and run `ax version` to verify.

The first regular `ax` command that a new version runs inside an initialized project rewrites the managed IDE instruction files there once, and records that version in `.ax/ide-seed-version`. The hidden hook commands, `ax version`, `ax uninit` and `ax uninstall` never do this.

---

## Telemetry

![ax telemetry --help](/screenshots/cli-help-telemetry.png)

### `ax telemetry [on|off|status]`

![ax telemetry](/screenshots/cli-run-telemetry.png)

Anonymous usage telemetry (command names and coarse buckets — never source code or paths).

| Argument | Description |
|---|---|
| `on` | Enable telemetry |
| `off` | Disable telemetry |
| `status` | Show current setting (default when omitted) |

```bash
ax telemetry status
ax telemetry on
ax telemetry off
```

`ax install` without `--yes` asks once whether to share usage data and stores the answer. When it runs without a terminal (a script, CI or an IDE task), it does not ask and stores nothing, so the question comes back on the next interactive install.

`ax telemetry off` also reaches processes that are already running, such as an MCP server or `ax web`: they re-read the setting when it changes. Usage they counted before the change is dropped rather than queued, and a batch they were already sending is checked against the setting right before the send and dropped, not put back to be sent if telemetry is turned on again later. `DO_NOT_TRACK` and `AX_TELEMETRY=0` also stop a send in progress.

---

## Context savings

![The trend of missing context per day](/screenshots/ax-admin-detail-preflight-missing-trend.png)

### `ax savings`

Estimated context-token savings from graph queries. Stored locally in `~/.ax/usage.db`. Each graph MCP call, and each CLI command with that MCP twin (`ax explore`, `ax query`, `ax node`, and the rest of the graph commands), logs response size and a counterfactual file-read estimate. Commands with no twin, such as `ax install`, are not logged. The combined total is what `ax savings` reports.

Every CLI command that has an MCP twin (`ax recall` and `ax_recall`, `ax history` and `ax_history`, `ax sync` and `ax_sync`, and so on) writes the same call log row as that MCP call when an agent runs it through a pipe: the characters and estimated tokens of what it printed, the savings, the session and the request, with transport `cli`. The output still reaches the caller unchanged. A command typed in a terminal is logged without its reply size, because nothing is captured from a terminal. The **Call log** in AX Admin shows CLI and MCP rows side by side.

![CLI calls in the call log, transport cli, with their reply size](/screenshots/cli-call-log.png)

| Flag | Type | Default | Description |
|---|---|---|---|
| `--period` | string | `month_to_date` | `week` \| `month_to_date` \| `month` \| `year` \| `custom`. Any other value is an error (also for `ax costs`) |
| `--from` | `YYYY-MM-DD` | — | Start date (required for `custom`) |
| `--to` | `YYYY-MM-DD` | — | End date (optional for `custom`); a `--to` before `--from` is rejected |
| `--json` | flag | — | JSON summary with per-tool and daily breakdown |

Days are bounded in your local time zone. On a day whose midnight does not exist (clocks jump forward at 00:00) the day starts at the first valid local time; on a day whose midnight happens twice it starts at the first one.

```bash
ax savings
ax savings --period week --json
ax savings import --all
ax savings import --claude --cursor
ax savings tag-session --session-id <uuid> --model composer-2.5-fast
ax savings hook install
```

| Subcommand | Description |
|---|---|
| `import --all` | Import Cursor, Claude Code and GitHub Copilot CLI session transcripts. Copilot CLI sessions are read from `~/.copilot/session-state` (or `$COPILOT_HOME/session-state`); a session's tokens are the per-model totals of its `session.shutdown` event, so a session that is still open is counted once it ends. Its project is the known ax project that holds the session's git root or working folder |
| `tag-session` | Manually record model name for a session id |
| `hook install` | Install the Cursor sessionStart hook into `~/.cursor/hooks/` (executable) and merge it into `~/.cursor/hooks.json`; a `hooks.json` that is not valid JSON is left untouched with a message |

In ax-admin, the **Usage** page shows cost and savings; it needs the admin grant. See [Token savings](/guides/token-savings/).

### `ax pricing`

![ax pricing](/screenshots/cli-run-pricing.png)

Daily model price sync from [OpenRouter](https://openrouter.ai/models) (no API key). Snapshots land in `~/.ax/usage.db` and drive the USD estimates of `ax savings`. The MCP server syncs once per calendar day; use this command to force or inspect.

| Subcommand | Description |
|---|---|
| `sync` | Fetch today's prices (`--force` re-fetches even if already synced) |
| `status` | Last sync, row counts |
| `list` | Latest OpenRouter rates (`--json`) |
| `history <model>` | Daily series for the one catalog model that best matches the id or name, over the last `--days` calendar days (`--json`) |

```bash
ax pricing sync
ax pricing sync --force
ax pricing status
ax pricing list
ax pricing list --json
ax pricing history claude-sonnet --days 30
```

Optional overrides in `~/.ax/pricing.toml` always win over synced rates. The file is read once when the process starts, so restart a running `ax web` or MCP server after you edit it.

### `ax costs`

![ax costs --help](/screenshots/cli-help-costs.png)

Quote imported agent turns from the price catalog. Known events are estimates. Missing tokens or a missing model rate stay unknown and are left out of the dollar total. This does not replace `ax savings`.

| Subcommand | Description |
|---|---|
| (default) | Summary for the selected period (`--period`, `--from`, `--to`, `--json`) |
| `today` | Spend since local midnight |
| `month` | Month to date |
| `session` | Breakdown labeled by model within each reported group |
| `model` | Breakdown by model |
| `project` | Breakdown by project |
| `limits` | Plan limits according to Claude (week, 5h when sent) recorded by `ax statusline`, with resets, the same week in ax's transcript tokens (with and without cache reads) and the top threads. `--range 24h\|7d\|30d\|90d\|all` (default `30d`), `--json` |

```bash
ax costs
ax costs today
ax costs month
ax costs model
ax costs limits --range 7d
ax costs limits --json
```

### `ax statusline`

![ax statusline --help](/screenshots/cli-help-statusline.png)

Claude Code's status line command. Claude Code pipes a JSON object on stdin after each response; when the plan has limits it holds `rate_limits.<window>.used_percentage` and `resets_at`. `ax statusline` stores them in `~/.ax/usage.db` (when a value changes, and at least hourly) and prints `model · ctx % · week %` (and every other window Claude Code sent, such as `5h`). A status line you had before runs first with the same input; its output stays. It never fails loudly: bad input still prints a line and exits 0. See [Plan limits according to Claude](/guides/token-savings/#plan-limits-according-to-claude).

| Subcommand | Description |
|---|---|
| (none) | The status line itself (what Claude Code runs) |
| `install` | Set `statusLine` in `~/.claude/settings.json` to `ax statusline`; an existing command is kept in `~/.ax/statusline.json` and chained, never overwritten. Clears an earlier opt-out |
| `uninstall` | Put your own status line back (or remove ax's) and keep it off on `ax install`, `ax init` and `ax upgrade` |
| `status` | What the status line runs now |

```bash
ax statusline install
ax statusline status
ax statusline uninstall
echo '{"model":{"display_name":"Opus"},"rate_limits":{"seven_day":{"used_percentage":78,"resets_at":1797429600}}}' | ax statusline
```

### `ax agent economics`

![ax agent economics --help](/screenshots/cli-help-agent-economics.png)

Estimated tokens and catalog cost for a Pi session recorded by the Ax adapter. Tool output tokens are estimates of what was delivered into context. Tool execution itself is not priced as model tokens. Missing rates stay unknown. Without `--session` the totals cover every recorded session and the report says `(all sessions)`; `--session` limits every figure to that session. Each model is listed once.

```bash
ax agent economics
ax agent economics --session abc123
ax agent economics --json
```

### `ax agent optimize`

![ax agent optimize --help](/screenshots/cli-help-agent-optimize.png)

Savings advice: where a cheaper call would have done. The report is advisory. It joins two sources and puts the most avoidable tokens first:

- **Stored advice**, written when the read guard or the agent runtime saw a file read or a search that the graph could answer. Each item is listed under the tool that was called (`read`, `rg`) with the tool to use instead (`ax_node`, `ax_explore`). A read the guard stopped is sized at a quarter of the file's bytes; a search, whose output never existed, shows `size not measured`.
- **The call log** of this project over the last 30 days: answers over 2,000 tokens per tool (`large-answer`, avoidable is what was above the threshold) and tools with three or more failed calls (`failed-calls`).

`optimization.mode` defaults to `observe`. `optimize` approves only high-confidence deterministic rules and does not rewrite Pi's transcript.

```bash
ax agent optimize
ax agent optimize --json
```

### `ax budget`

![ax budget --help](/screenshots/cli-help-budget.png)

Plan, simulate, and store a local monthly budget. Decisions are allow, warn, or deny. Ax does not block a provider API call.

| Subcommand | Description |
|---|---|
| `plan` | Monthly, daily, and hourly allowance (`--json`). It also lists the orchestration limits of the budget settings (`orchestrationLimits`, see `ax run budget`) with each one's scope, period, kind, used and remaining (`orchestration` in the JSON). While the orchestration module is off it lists the limits only and does not open the orchestrator database |
| `simulate` | Scale recorded cycle cost (`--cycles`, `--days`, `--model`, `--strategy`, `--cost-per-cycle`, `--json`). `--strategy` takes `cheap`, `balanced` or `quality`; any other value is an error |
| `set` | Write `~/.ax/config.json`, or the project's `ax.json` with `--project` (`--monthly`, `--currency`, `--usd-per-eur`, `--working-days`, `--hours`, `--warning`, `--critical`, `--hard`, `--enabled true\|false`). Amounts must be positive, the currency USD or EUR, working days 1 to 23; saving switches the budget on unless `--enabled false` |
| `reset` | Restart budget counting from now: earlier spend this month is no longer compared with the budget, and nothing is deleted. Stored as `budget.resetAt` in `~/.ax/config.json`, or in the project's `ax.json` with `--project`. `--undo` removes it. A reset from an earlier month has no effect |

```bash
ax budget plan
ax budget simulate --cycles 500
ax budget set --monthly 60 --currency eur --usd-per-eur 1.08 --working-days 22 --hours 8 --mode balanced --context-tokens 12000
ax budget set --project --monthly 150 --currency usd   # this project only, same as ax_budget action=set
ax budget set --project --enabled false
ax budget reset --project            # same as ax_budget action=reset
ax budget reset --project --undo
```

### `ax mcp remote`

![ax mcp remote --help](/screenshots/cli-help-mcp-remote.png)

Run project-scoped MCP behind your existing HTTPS tunnel. The dedicated listener uses loopback port 7081 unless `--port` says otherwise; it does not expose the Command Center administration API of the full ax. Native browser login uses Authorization Code + PKCE and the operating system credential store.

`ax mcp remote init` writes a new configuration for one project: the project folder (it needs `ax init` first), the built-in sign-in and one API key. It prints the key once, the `serve` command and the local address to connect to, and stores only the key's SHA-256. It never replaces an existing file; add keys to one with `ax mcp remote key`.

| Flag | Description |
|---|---|
| `--config` | Configuration file to create (default: `.ax/remote-mcp.json` in the project folder) |
| `--path` | Project folder (default: the current folder) |
| `--project` | Project ID in the MCP address (default: made from the folder name, for example `vlk-ai-marketplace`) |
| `--public-url` | HTTPS origin of a tunnel or proxy in front of the server (default `https://localhost`, for use on this computer) |
| `--key-id`, `--grant` | Name and grant of the key (default `admin`, `admin`; grants `read`, `write`, `admin`) |
| `--port` | Port used in the printed `serve` command and address (default `7081`) |
| `--json` | JSON output, with the token |

```bash
ax mcp remote init
ax mcp remote init --config ~/.ax/remote-mcp.json --path /absolute/path/my-project --project my-project
ax mcp remote init --config /etc/ax/remote-mcp.json --public-url https://ax.example.com --key-id ci --grant read
ax mcp remote register --config /absolute/path/remote-mcp.json --name "Team Ax"
ax mcp remote register --config /absolute/path/remote-mcp.json --native-client-id YOUR_NATIVE_PUBLIC_CLIENT_ID --cursor-client-id YOUR_CURSOR_PUBLIC_CLIENT_ID --vscode-client-id YOUR_VSCODE_PUBLIC_CLIENT_ID
ax mcp remote serve
ax mcp remote serve --config /absolute/path/remote-mcp.json --port 0
ax mcp remote serve --config /absolute/path/remote-mcp.json --port 0 --socket /absolute/path/ax-remote.sock
ax mcp remote key --config /absolute/path/remote-mcp.json
ax mcp remote key --config /absolute/path/remote-mcp.json --id ide-laptop --grant read --project my-project
ax mcp remote key --json
ax mcp remote login --url https://ax.example.com/projects/my-project/mcp --client-id YOUR_NATIVE_CLIENT_ID
ax mcp remote status
ax mcp remote proxy --url https://ax.example.com/projects/my-project/mcp
ax mcp remote logout --url https://ax.example.com/projects/my-project/mcp
```

`--config` accepts an absolute path, a path relative to the current folder, or a path that starts with `~`. `~/` and `~\` expand to your home folder on every platform, also in PowerShell and cmd, which pass `~` to programs unexpanded. Drive letters, UNC paths, spaces and non-ASCII names work as given. An error names the resolved path.

```bash
ax mcp remote serve --config ~/.ax/remote-mcp.json --port 0
```

Without `--config`, `init` writes `<project>/.ax/remote-mcp.json`, and `serve` uses the first `.ax/remote-mcp.json` in the current folder or a folder above it, else `~/.ax/remote-mcp.json`. `serve` listens on port `7081` unless `--port` says otherwise. `register` saves validated public project export metadata without starting the server or signing in. `serve` registers metadata automatically. `key` creates an API key: it prints the token once and its SHA-256, and with `--config` adds the hash to that configuration under `--id` (default `admin`). `--grant` is `read`, `write` or `admin` (default `admin`, what [ax-admin](/guides/remote-admin/) needs for its management pages); `--project` limits the key to the named projects, and without it the key covers every project in the configuration. The file is changed only when the result is a configuration `serve` accepts; restart `serve` to load the key. Without `--config` nothing is written and the entry to paste is printed. The optional Unix socket supports macOS/Linux. `login --write` requests additional memory/policy permissions; the server must also grant them. Configure your OAuth issuer and client registrations before connecting. See [Remote MCP and browser login](/guides/remote-mcp/) for configuration, Cloudflare routing, ChatGPT registration and deployment limits.

### `ax mcp audit`

![ax mcp audit](/screenshots/cli-run-mcp-audit.png)

Correlate `<project>/.ax/mcp-verbose-*.log` (daily files) with a Cursor agent transcript and score MCP quality (preflight, enrichment, explore-before-grep, correlation). Persists a snapshot to `.ax/audit/latest.json`. Exit code `2` when critical findings are present, with or without `--json`.

CLI graph and policy commands (`ax explore`, `ax node`, `ax query`, `ax remember` / `ax recall`, `ax preflight`, `ax policy match|index|guard|skill`, …) append the same inbound/outbound shapes as MCP (branded `[ax]`) from **ax 8.4.4**, plus Internal domain lines. See [MCP Logging & Quality — Directions](/guides/mcp-quality/#directions-inbound-outbound-internal).

Scoring notes:

- Enrichment attaches `enrich` / `enrich done` lines (including `final_inject_chars`) to the open `ax_preflight` cluster so empty-inject false positives are avoided.
- Cursor transcripts often lack JSON timestamps; the auditor parses embedded `<timestamp>…</timestamp>` markers and carries them onto following tool calls so the rolling window matches verbose activity.
- Untimed transcripts (no embed/JSON ts) are capped and capacity-matched against the verbose window; when verbose is quiet in-window, the whole-session transcript tail is dropped so idle windows do not false-flag `UncorrelatedTool` / `VerboseGap`.
- Tool mix prefers the richer of verbose vs transcript counts for explore/graph/preflight/guard (`CallDynamicTool` included).
- Default session pick prefers the recent transcript with the most ax tool calls (avoids linking an empty newest chat).
- Verbose lines may include `session=<uuid>` (from the Cursor sessionStart hook / `AX_CURSOR_SESSION_ID`) for tighter transcript↔log correlation — run `ax savings hook install` once per machine.
- MCP error clusters that recover with a successful same-tool retry within 60s do not penalize the score.
- When verbose log files exist but have no clusters in the window, `UncorrelatedTool` is medium (widen `--window-minutes` or pass `--session`) instead of critical "enable verbose".

| Flag | Type | Default | Description |
|---|---|---|---|
| `--session` | uuid \| path | latest transcript | Cursor session id or `.jsonl` path |
| `--window-minutes` | number | `30` | Rolling window when no `--session` |
| `--json` | flag | — | Machine-readable `QualitySnapshot` |

```bash
ax mcp audit
ax mcp audit --window-minutes 60
ax mcp audit --session <uuid>
ax mcp audit --session path/to/transcript.jsonl --json
```

---

## Cursor auth switching

![The rule style from Cursor and from Copilot in the conflict view](/screenshots/ax-admin-shared-policy-conflict.png)

### `ax cursor auth`

![ax cursor auth --help](/screenshots/cli-help-cursor-auth.png)

Save and restore Cursor IDE auth sessions for fast subscription switching. Snapshots `cursorAuth/*` keys from `%APPDATA%\\Cursor\\User\\globalStorage\\state.vscdb` plus `auth.json` into `~/.ax/cursor-auth/`. The snapshots hold your Cursor access and refresh tokens, so on macOS and Linux that folder is readable only by you (0700) and each file in it is 0600.

| Subcommand | Description |
|---|---|
| `status` | Show live plan, email, login method |
| `list` | List saved profiles |
| `save <name>` | Snapshot current Cursor auth |
| `use <name>` | Apply a saved profile (restart Cursor after) |
| `show <name>` | Inspect a saved profile without applying |

| Flag | Applies to | Description |
|---|---|---|
| `--label` | `save` | Human-readable profile label |
| `--from-auth-json` | `save` | Bootstrap from stale `auth.json` only |
| `--email`, `--membership`, `--subscription-status`, `--sign-up-type` | `save` | Override metadata when bootstrapping |
| `--force` | `use` | Apply while Cursor is running (still restart after) |
| `--json` | all | JSON output |

Close Cursor before `use`, then restart Cursor after switching.

`use` replaces every `cursorAuth/*` key in one transaction, so Cursor never holds a mix of two accounts. A key the saved profile does not have, such as the cached email of a profile saved with `--from-auth-json`, is removed rather than kept at the previous account's value; Cursor fills it in again after the restart. Tokens missing from the saved keys come from the profile's own `auth.json`. A profile with no access token is refused and leaves Cursor's sign-in unchanged.

```bash
ax cursor auth status
ax cursor auth save enterprise --label "Work"
ax cursor auth save personal --from-auth-json --email you@gmail.com --membership pro_plus
ax cursor auth list
ax cursor auth use personal
ax cursor auth use enterprise
```

---

## Explore offload

![Explore answering where totals are rounded](/screenshots/ax-admin-page-code-explore-another.png)

### `ax offload`

![ax offload --help](/screenshots/cli-help-offload.png)

Configure optional LLM offload for `ax explore` (BYO OpenAI-compatible API). Stored in `~/.ax/config.json`. Offload is off until `set-endpoint` saves an endpoint or `AX_OFFLOAD_URL` is set; an API key in the environment alone does not enable it, and `ax init` only prints the command when it finds a provider key.

#### `ax offload status`

Show current endpoint and key env var name. When offload is off and a provider key is in the environment, `suggestion` names the command that would enable it. `last_error` holds the last failed offload request made by the same process (status code and the start of the provider's reply); a separate `ax offload status` run starts with none.

```bash
ax offload status
```

#### `ax offload set-endpoint <url>`

| Argument / flag | Type | Description |
|---|---|---|
| `url` | required | Base URL (must end with `/v1`) |
| `--key-env` | string | Environment variable holding the API key |

```bash
ax offload set-endpoint https://api.openai.com/v1 --key-env OPENAI_API_KEY
```

#### `ax offload clear`

Remove offload configuration.

```bash
ax offload clear
```

---

## Neural

![Settings, Neural Intelligence: each part with its own switch and the key it sets](/screenshots/ax-admin-settings-neural.png)

### `ax neural`

![ax neural --help](/screenshots/cli-help-neural.png)

Neural Intelligence is required. Project `ax.json` cannot turn it off. Memory embeddings stay `hash-v1`. The default binary does not link an ML runtime. Context ranking, prediction, and graph suggestions run in process and do not call a language model. CLI JSON matches the `ax_neural_*` MCP tools, and the flags use the same fields. A value in the `neural` section of `ax.json` that is invalid keeps its default while every valid setting still applies; each invalid value and each unknown key (for example a misspelled section name) is listed in `configError`, which `explain` shows and a refused `feedback` or `predict` repeats. `--path` and the current directory resolve to the nearest project with `.ax/ax.db`, the same root the MCP server uses.

```bash
ax neural status
ax neural explain
ax neural benchmark
ax neural evaluate
ax neural feedback run-42 parser success --skill-id parse-errors --context-id memory:parser-lines
ax neural graph
ax neural export --out neural-feedback.json
```

- `status` shows measured numbers when the project database answers: feedback rows, the token delta from dropped duplicate blocks, rank latency per preflight, the last evaluated precision, and promoted models. A number that was not measured is reported as unavailable.
- `benchmark` scores the fused hash-v1 recall pipeline on the built-in coding fixture in a temporary database. It reports hits per question family and the measured query latency. It does not open `.ax/ax.db` and it does not download a model.
- The lexical challenger (`lexical-semantic-cpu`) is admitted only when it beats hash-v1 on held-out paraphrase questions (`benchmarks/memory/paraphrase-held-out.json`) that were not used to write its synonym table. Both are measured on that set; nothing is compared with a stored number. `benchmark` shows the result under `heldOut`, and `challengerFamilies` keeps the challenger's scores on the coding fixture's own paraphrase question. While the challenger is not admitted, search, `status`, `models` and the other commands stay on hash-v1. With the current held-out set it is not admitted.
- `evaluate` holds out each coding-fixture question in turn, predicts its memories from the rest, and stores precision, false-positive rate, and coverage for `status`.
- `feedback` takes `--context-id`, `--skill-id`, and `--rule-id` (repeat each for more), plus `--retry-count`, `--input-tokens`, and `--output-tokens`. It is refused unless `neural.learning.feedback_collection` is true.
- `learn` trains a ranking prior from this project's stored feedback and never promotes it. It reads stored feedback only while `neural.learning.feedback_collection` is true, and reports `applied: false` with a reason when collection is off or there are no feedback rows. The MCP tool also takes `rows` to train on rows you pass instead.
- `graph` reads this project's edges and successful feedback and stores suggestions labeled `predicted`. It never writes edges. `--edges '<json array>'` previews suggestions for the edges you pass and stores nothing. It returns nothing while `neural.graph.enabled` is false.
- `rank <query> --blocks '<json array>'` ranks blocks the way preflight does.
- `register <model-id> <version> <checksum>` takes `--model-type`, `--dataset-version`, `--platforms`, and `--metrics '<json object>'`. Registering does not promote.
- `promote` needs `--explicit` and only accepts a model ax can measure itself: the installed ONNX model `onnx-minilm-l6-v2` (`~/.ax/models/all-MiniLM-L6-v2.onnx` with its `tokenizer.json`). During the promote ax runs that file through the embed bake-off. The promote is refused when the file's checksum (`blake3:<hex>`) differs from the checksum the version was registered with, or when the bake-off does not admit it over hash-v1. Admission needs paraphrase recall@3 above hash-v1, held-out recall@3 no lower than hash-v1, and no regression against hash-v1 in the locked families `named_trigger`, `abstention`, and `delivery_budget`: in each, the model must hit at least as many questions as hash-v1 in the same bake-off. Any other model id is refused with a message that ax cannot run it, whatever `--metrics` it was registered with. Registered metrics are stored for reference and are never read as evidence. A build without the ONNX runtime (the `neural-ort` feature; the standard binaries do not link it) refuses every promote. ax hashes the model file at every promote: when you replace `all-MiniLM-L6-v2.onnx` while the MCP server runs, the server loads the new file before it measures it, so the checksum it checks is the file on disk. It reads the model once and builds the runtime session from the same bytes it hashes. Replacing `tokenizer.json` also makes the server load the model again; the checksum covers the model file only. Promotes run their measurements one at a time, so a second promote cannot load a replaced model in the middle of another promote's bake-off. When the model the bake-off reports is not the one the promote loaded, the promote is refused with `the installed model changed while it was measured`; run it again.
- `rollback <model-id>` returns to the version that was promoted before the current one. It selects only a version that ax measured when it was promoted, and only while that version keeps the checksum it was measured with. Promotions made before ax measured promotions (any model id promoted from registered `--metrics`) stay in the database: `status` lists them under `promotedModels` with `"measured": false`, and rollback skips them. A legacy promotion of `onnx-minilm-l6-v2` stays listed until a measured version of that model is promoted. A legacy promotion of any other model id stays promoted for good: promote refuses that id and rollback skips the unmeasured version, so ax has no command that clears it. It has no effect at runtime: search and the other commands stay on hash-v1, and the row is only reported. Clearing a project's data also removes its measurement records, so rollback then skips the versions that project promoted.
- `export --out <file>` writes feedback rows for an offline trainer. It leaves out the project path, execution ids, and secret-shaped rows. It has no MCP tool and sends nothing.

---

## Web UI

![ax admin --help](/screenshots/cli-help-admin.png)

Full ax only. Not in headless ax. The full ax is no longer released; see [Headless ax and ax-admin](/guides/phase-out/).

For a visual interface next to headless ax, run [`ax admin`](#ax-admin).

### `ax web [path]`

![ax web --help](/screenshots/cli-help-web.png)

Full ax only. Not in headless ax. The full ax is no longer released; see [Headless ax and ax-admin](/guides/phase-out/).

Local web UI — graph browser, policy editor, token usage dashboard, Command Center tab.

| Argument / flag | Type | Default | Description |
|---|---|---|---|
| `path` | optional | cwd | Project root |
| `--port` | number | `7070` | Listen port |
| `--open` | flag | — | Open browser after start |

Set `AX_WEB_READONLY=1` for browse-only mode.

When the port is taken by an earlier `ax web`, that process is asked to stop (then force-stopped after 3 seconds) and the new server takes the port. When any other program holds the port, `ax web` leaves it running and exits with a message naming the program; pick another port with `--port`.

`ax web` stops on Ctrl+C, and on Unix also on SIGTERM (systemd, Docker, an IDE). Requests still open get 3 seconds to finish; live event streams from an open Command Center tab are then closed, so a tab left open never keeps the server running.

On start, `ax web` checks GitHub for a newer release (skips the 24-hour `~/.ax/update-check.json` cache) and prints the boxed notice to stderr **before** the server blocks. Disable with `AX_NO_UPDATE_CHECK=1`. Short commands still check after they exit.

```bash
ax web
ax web ./my-repo --port 8080 --open
```

### `ax desktop [path]`

![ax desktop --help](/screenshots/cli-help-desktop.png)

Full ax only. Not in headless ax. The full ax is no longer released; see [Headless ax and ax-admin](/guides/phase-out/).

Native wgpu Command Center (egui/eframe). Embeds `ax-web` in-process — same `/api` as the browser UI, no browser required. See [Desktop Client](/guides/desktop-client/).

| Argument / flag | Type | Default | Description |
|---|---|---|---|
| `path` | optional | cwd | Project root (must contain `.ax/ax.db`) |
| `--port` | number | `7070` | Embedded `ax-web` listen port |
| `--bind` | string | `127.0.0.1` | Bind address |
| `--allow-anonymous-lan` | flag | off | Serve a non-loopback `--bind` without sign-in |

A bind address other than loopback needs Command Center sign-in (**Settings → Security**). Without it the server refuses to start, because anyone who can reach the address could read the project and run the agent. `--allow-anonymous-lan` (or `AX_WEB_ALLOW_ANONYMOUS_LAN=1`) starts it anyway and prints a warning. Even then, owner-only actions and the agent terminal work only from a browser on this computer at `http://127.0.0.1`.

```bash
ax desktop
ax desktop --port 17070
ax desktop ./my-repo --port 17070 --bind 127.0.0.1
```

### Desktop client binary (`ax-desktop`)

![Add connection with Browser sign-in: client ID, write and admin access](/screenshots/ax-admin-detail-browser-sign-in-form.png)

Full ax only. Not in headless ax. The full ax is no longer released; see [Headless ax and ax-admin](/guides/phase-out/).

Standalone binary from `crates/ax-desktop-client` (same UI as `ax desktop`):

```bash
cargo run -p ax-desktop-client -- .
./target-dev/release/ax-desktop . --port 17070
```

---

## Policy

![A re-run keeps the skills, rules and policy that are there](/screenshots/ax-admin-init-keep.png)

Policy commands manage `.agents/` rules and skills (legacy `.ax/policy/{rules,skills}` still indexes). See [Policy Engine](/guides/policy-engine/).

Most policy subcommands accept an optional `[path]` project root (default: current directory).

### `ax policy index [path]`

![ax policy index --help](/screenshots/cli-help-policy-index.png)

Index the rules and skills on disk (`.agents/`, and the older `.ax/policy/`) into SQLite. In **database** mode without `--force`, shows DB counts only.

| Flag | Description |
|---|---|
| `--force` | Re-import from disk (database mode) or full replace (files mode) |

```bash
ax policy index
ax policy index --force
```

### `ax policy import [path]`

![ax policy import --help](/screenshots/cli-help-policy-import.png)

Import `.mdc` / `SKILL.md` from disk into database (merge — keeps DB-only rows).

```bash
ax policy import
ax policy import ./my-project
```

With `--from-host <host>` it moves the skills and agents a host keeps in its own folders into ax, once. They keep their names; the host files are then written again as copies ax generates (marked `generated by ax`), so the host still reads them and you change them in ax from then on. The originals are backed up under `~/.ax/backups/host-import/<time>/`. Skills move before agents, so an agent that names a skill finds it. An item ax already holds under that name is a conflict: it is reported and nothing is duplicated.

| Flag | Description |
|---|---|
| `--from-host <host>` | `copilot` or `claude` |
| `--user` | Your personal folders (`~/.copilot/agents`, `~/.agents/skills`, `~/.copilot/skills`, `~/.claude/agents`, `~/.claude/skills`) into your personal ax policy (`~/.ax/private_policy`, scope `private_user`). Without it: the project's folders (`.github/agents`, `.github/skills`, `.claude/agents`, `.claude/skills`) into the project's `.agents/` |
| `--dry-run` | Report what would move; write nothing |
| `--json` | `{ host, level, dryRun, imported, conflicts, exports }` |

```bash
ax policy import --from-host copilot --user --dry-run
ax policy import --from-host copilot --user
ax policy import --from-host claude
```

### `ax policy dedup [path]`

![ax policy dedup --help](/screenshots/cli-help-policy-dedup.png)

Remove project rules and skills that `~/.ax/global.db` already holds. A longer project copy is first promoted into the global row as a new version. Every removed body is kept as a revision; files on disk are not touched. This also runs automatically after sync, policy index, `ax global sync`, `ax install`, and, in the full ax, in `ax web` every 10 minutes. Exits non-zero when the run stops on an error. `--dry-run` on a `global.db` from before this feature reports that the schema is older; any real run upgrades it.

```bash
ax policy dedup --dry-run
ax policy dedup
ax policy dedup --json
```

### `ax policy pull <git-url> [path]`

![ax policy pull --help](/screenshots/cli-help-policy-pull.png)

Clone a remote git policy registry into `.ax/policy/vendored/<name>/`, merge its `rules/*.mdc` and `skills/<name>/` into the project's agents folder (`.agents/` unless `policy.agentsDir` says otherwise), and re-index.

- The new clone replaces the vendored copy only after `git clone` succeeded; a failed clone keeps the previous copy.
- A local rule or skill with the same name that differs from the remote one is kept and reported. Pass `--force` to replace it. Identical items are left alone.
- Symlinks in the remote repository are never followed or copied, and a `rules/` or `skills/` folder that resolves outside the clone is refused.
- A remote tree larger than 5,000 files, 50 MB or 16 nested folders is refused before anything is written.
- A URL that starts with `-` is refused.

| Argument / flag | Type | Description |
|---|---|---|
| `git-url` | required | HTTPS or SSH git URL |
| `--name` | string | Vendor subdirectory name (default: repo name) |
| `--force` | bool | Replace local rules and skills that differ from the remote copy |

```bash
ax policy pull https://github.com/acme/ax-org-policy.git
ax policy pull git@github.com:acme/ax-org-policy.git --name org
```

### `ax policy shared`

![ax policy shared --help](/screenshots/cli-help-policy-shared.png)

Shared global locations: a folder colleagues fill (a synced drive) or a team policy git repository, read for every project on this computer and shown in [AX Admin](/guides/shared-by-colleagues/#shared-global-locations) with their source. Nothing is copied into a project until you adopt an item there.

| Command | Description |
|---|---|
| `ax policy shared add <folder or git address> [--name <name>]` | Register a location. A folder must exist and be absolute, and may not be the disk root or your home folder. A git address is cloned into `~/.ax/shared/<id>`. An address with a password or token in it is refused. |
| `ax policy shared list [--json]` | The locations, with when each was last synced and the last error |
| `ax policy shared sync [<id>]` | Pull now (`git pull --ff-only`). Without an id, every location. |
| `ax policy shared remove <id>` | Forget a location. Its files stay on disk. |

The list is kept in `~/.ax/shared-sources.json`. Git runs without prompts, using your SSH key or credential helper. `ax init --shared-policy <location>` and `ax install --shared-policy <location>` register a location while setting up.

```bash
ax policy shared add ~/Drive/team-policy --name "Team drive"
ax policy shared add git@github.com:acme/ax-policy.git
ax policy shared list
```

### `ax policy export [path]`

![ax policy export --help](/screenshots/cli-help-policy-export.png)

Export database policy to files.

| Flag | Default | Description |
|---|---|---|
| `--out` | `.ax/policy/export` | Output directory |

```bash
ax policy export
ax policy export --out ./policy-backup
```

### `ax policy match <prompt> [path]`

![ax policy match --help](/screenshots/cli-help-policy-match.png)

Policy search. Test which indexed rules and skills match a prompt. This does not search the public skills catalog; that is [`ax skill search`](#ax-skill).

| Argument / flag | Type | Description |
|---|---|---|
| `prompt` | required | Prompt text to match |
| `--file` | string (repeat) | Open/changed file paths for glob matching |
| `--json` | flag | JSON output |

```bash
ax policy match "deploy to production" --file src/ship.rs
ax policy match "utf8 bom" --json
```

### `ax policy rules [path]`

![ax policy rules --help](/screenshots/cli-help-policy-rules.png)

List indexed rules.

| Flag | Description |
|---|---|
| `--json` | JSON output |

```bash
ax policy rules
ax policy rules --json
```

### `ax policy managers`

![ax policy managers](/screenshots/cli-run-policy-managers.png)

Who besides the owners may change the global rules and skills of this machine. The CLI acts as the owner of `~/.ax`. See [Global rules and skills](/guides/global-policy/#appoint-managers-from-the-command-line).

| Command | Description |
|---|---|
| `ax policy managers list [--json]` | Owners, appointed managers (with whether each holds the capability now) and who could be appointed |
| `ax policy managers grant <member> [--json]` | Appoint an active, not read-only team member |
| `ax policy managers revoke <member> [--json]` | Revoke the appointment; it works at once, also for tokens in use |

```bash
ax policy managers list
ax policy managers grant dana
```

### `ax policy skills [path]`

![ax policy skills --help](/screenshots/cli-help-policy-skills.png)

List indexed skills.

| Flag | Description |
|---|---|
| `--json` | JSON output |

```bash
ax policy skills
ax policy skill startup
```

### `ax policy agents [path]`

![ax policy agents --help](/screenshots/cli-help-policy-agents.png)

List the project's agent definitions: the files in `.agents/agents/`, the third kind of policy next to rules and skills. Each line says whether the agent is disabled and whether its copy in `.claude/agents/` was written by Ax or is in conflict with a file Ax did not write. Agent files that policy does not hold yet are listed as `found`, each with the name it would get on import: files in `.claude/agents/` of the project (subfolders included), in `~/.claude/agents/`, and in the agent folders of Cursor, GitHub Copilot, Codex, Gemini CLI, OpenCode, Kiro and Qwen Code in the project. Import one in ax-admin (**Import agents**) or with `ax tool ax_policy_manage` (`action: "import"`, `source`, `path`). Policy files Ax could not use are listed on standard error as `not used`, with the reason.

| Flag | Description |
|---|---|
| `--json` | `{ agents, private, unmanaged, found, problems }`, the same rows as the MCP tool `ax_agents` |

Your personal agents (`~/.ax/private_policy/agents/<name>.md`, scope `private_user`) are listed too, marked `[personal]`, and `[shadows the project agent]` when the project has an agent of the same name: for you the personal one wins. A personal agent with `exportTo: [copilot]` (the default for a new one when GitHub Copilot is used here) has a generated copy in `~/.copilot/agents/<name>.agent.md`; ax never writes a personal agent into the project's `.github/agents`.

```bash
ax policy agents
ax policy agents --json
```

`ax policy index` reads the agent files too and names them in its count line (`Indexed 12 rules, 4 skills, 2 agents`). A file with broken frontmatter is reported by path and skipped. It also writes the generated IDE copies again from the ax copies (items with `exportTo` in their frontmatter) and names each copy that changed, and each hand-written file in the way, which it never writes over.

### `ax skill`

![ax skill --help](/screenshots/cli-help-skill.png)

Skill search. `ax skill search <query>` queries the public skills catalog. Install a skill from GitHub, GitLab, Azure Repos, a well-known URL, or a local directory. Publish sends one named skill. Searching rules and skills already in the project is [`ax policy match`](#ax-policy-match-prompt-path).

```bash
ax skill search react
ax skill add vercel-labs/agent-skills --skill web-design-guidelines
ax skill add https://gitlab.com/group/repo
ax skill add https://dev.azure.com/org/project/_git/repo
ax skill add https://example.com/.well-known/agent-skills/pdf
ax skill list
ax skill publish pdf --remote https://github.com/you/skills.git
ax skill audit pdf
ax skill audit pdf --verdict verdict.json
ax skill audit pdf --source owner/repo
ax skill brief
ax skill brief pdf
ax policy quality english-only
ax skill report-installs --on
```

Installed skills are usable immediately. A source is an `owner/repo` GitHub shorthand (letters, digits, `.`, `-` and `_` only), `git@github.com:owner/repo.git`, an https URL, or a local path; scp-style `user@host:path` for any host other than github.com is refused with a hint to use the https URL. Git clones always use https and keep a self-hosted port such as `https://gitlab.internal:8443/team/skills`. In a tree URL such as `https://github.com/o/r/tree/feature/x/skills/pdf`, a missing branch `feature` is retried as `feature/x` with path `skills/pdf`, and so on for up to eight segments. Azure `path` and `version` query values are percent-decoded. For a well-known URL, every file the index lists must be relative to the index or on the same origin (scheme, host and port); a file on another server is refused, and so is a redirect that leaves that origin. A relative entry must be a plain relative path: absolute, drive, UNC and `..` paths (backslashes included) are refused. Each download stops at 25 MiB. Skill downloads over HTTP (well-known indexes and their files, catalog search) use http or https only and refuse local hosts, private addresses, embedded credentials, and redirects to any of these. To install from an intranet skill index, list its host names in `allowPrivateHosts` in `.ax/skill-catalog.json`, for example `{"allowPrivateHosts": ["skills.corp.example"]}`: the CLI (`ax skill add`, `ax skill audit --source`) then fetches from those hosts, and from redirects to them, even when they resolve to a private, shared (100.64.0.0/10) or loopback address, and logs a warning each time. The list is empty by default. The Command Center install (`POST /api/policy/skills/catalog/install`) applies the same origin, address and size rules but does not read `allowPrivateHosts`, so an intranet index is installed with the CLI. A skill folder must carry the name in its `SKILL.md` frontmatter, except for a repository whose `SKILL.md` sits at the top level: that skill installs under its frontmatter name, without the repository's `.git` data. `ax skill audit` stores a quality report for one skill and does not hide it. `ax skill brief` prints the edits for skills and rules. `ax policy quality <id>` audits one rule file and stores the same kind of report. Preflight includes both, and `ax_rules` returns rule briefs in `audits`. The agent edits the named file and leaves the skill or rule enabled. `--source` audits a catalog candidate without installing it. The audit never follows a symlink: a symlinked `SKILL.md` or skill directory gives a `symlink` failure and an empty report instead of the target's content. An agent submits a verdict JSON file with `verdict` (`pass`, `revise`, or `reject`), scores `clarity`, `trigger`, `steps`, `files`, and `safety` from 1 to 5, and findings whose `evidence` quotes the skill text. Git sources and the publish remote (`--remote`, or `publishRemote` in `.ax/skill-catalog.json`) must be `https://`, `ssh://` or scp-style `user@host:path`; any other value, including one that starts with `-`, is refused before git runs, and so is a branch or tag that starts with `-`. Reporting an install to skills.sh stays off until `ax skill report-installs --on`.

### `ax policy stats [path]`

![ax policy stats --help](/screenshots/cli-help-policy-stats.png)

Per rule and skill over the last `--days` (default 30): how many preflight calls sent its body or only its name, in how many turns with evidence (the agent's transcript, for Claude Code and Copilot CLI, or later ax calls and `--used` feedback) it was used or opened, how often an agent fetched it when the preflight had not sent it, and its characters. `--agent` keeps one agent, `--kind rule|skill` one kind. A hook's `ax turn begin --agent …` preflight is not counted: its reply reaches no model. Same figures as MCP `ax_logs` with `quality: { items: true }`.

```bash
ax policy stats
ax policy stats --days 14 --agent copilot-cli --kind rule
ax policy stats --json
```

### `ax policy skill <name> [path]`

![ax policy skill --help](/screenshots/cli-help-policy-skill.png)

Print one skill body (markdown). `~/.ax/global.db` wins over the project `ax.db` on the same name.

| Argument | Description |
|---|---|
| `name` | Skill name |

```bash
ax policy skill release
ax policy skill azdo-pr-review
```

### `ax policy guard <file>`

![ax policy guard](/screenshots/cli-run-policy-guard.png)

Pre-write CRITICAL guard check. Built-in: UTF-8/BOM encoding, secrets paths. Generic: any CRITICAL rule can add a `guard: forbid-path: "<glob>"`, `guard: forbid-content: "<substring or /regex/>"`, `guard: require-content: "<substring or /regex/>"`, or `guard: require-skill: "<name>"` directive line to its body to opt into this check without code changes. Both content directives respect the rule's `globs`: `forbid-content` applies project-wide only when the rule declares no globs — no separate flag needed, directives are picked up automatically from indexed policy.

| Argument / flag | Type | Description |
|---|---|---|
| `file` | required | Path relative to project root |
| `-p`, `--path` | string | Project root (default: cwd) |
| `--delete` | flag | Run delete guard instead of write (default: write) |
| `--json` | flag | JSON output |

Exit code `1` when the operation is blocked, with or without `--json`.

```bash
ax policy guard README.md
ax policy guard .env --json
ax policy guard old-file.txt --delete
```

### `ax policy test [path]`

![ax policy test --help](/screenshots/cli-help-policy-test.png)

Policy health checks that hold on any initialized project: policy indexed, the `startup` skill present, every alwaysApply rule matched and injected, a new UTF-8 file allowed by the guard, and the bootstrap files in place. Checks that need a particular rule or folder (a CRITICAL UTF-8 rule, a secrets rule, `.cursor/`) report `skipped` when it is absent. Exits with status 1 when any check fails.

| Flag | Description |
|---|---|
| `--json` | JSON output |

```bash
ax policy test
ax policy test --json
```

### `ax policy sync [path]`

![ax policy sync --help](/screenshots/cli-help-policy-sync.png)

Verify managed policy instruction files (`.agents/skills/startup/SKILL.md`, …) and IDE bootstrap files (`.cursor/rules/ax.mdc`, `.continue/rules/ax.md`, `.continue/mcpServers/ax.json`, `AGENTS.md`, etc.). Required managed files are reported when missing or drifted; customized content is not rewritten unless you pass `--force`.

| Flag | Description |
|---|---|
| `--fix` | Restore **missing** managed files from embedded init templates |
| `--force` | With `--fix`, also overwrite drifted/customized managed files (destructive) |

```bash
ax policy sync
ax policy sync --fix
ax policy sync --fix --force
ax policy history
ax policy restore-item <id>
```

`restore-item` takes a rule id (`utf8-no-bom`), a skill name (`startup`) or a template path (`skills/startup/SKILL.md`). When a bundled rule and a bundled skill share the name, such as `subagents`, name the kind: `rule:subagents` or `skill:subagents`.

After `--fix` restores `.ax/policy/` files in database mode, run `ax policy import` so `ax.db` picks up the updated skill bodies.
### `ax policy capture <prompt> [path]`

![ax policy capture --help: capture a rule from a terminal](/screenshots/cli-help-policy-capture.png)

Propose or save a team rule from directive language (`always`, `you must`, `@rule`, …).

| Argument / flag | Type | Description |
|---|---|---|
| `prompt` | required | User prompt containing a directive |
| `--file` | string (repeat) | Open files (for glob inference) |
| `--yes` | flag | Save with defaults (skip interview) |
| `--json` | flag | JSON proposal or result |

```bash
ax policy capture "always update docs when adding a feature"
ax policy capture "never commit secrets" --file .env --json
```

### `ax policy storage`

![ax policy storage --help](/screenshots/cli-help-policy-storage.png)

Show or set policy storage mode (`files` vs `database`). Supports a **project default** plus **per-item overrides**, and lists configured `policy.roots` mounts.

#### `ax policy storage status [path]`

Show effective storage mode, config paths, project/global values, and `policy.roots`.

| Flag | Description |
|---|---|
| `--json` | JSON output |

```bash
ax policy storage status
ax policy storage status --json
```

#### `ax policy storage database [path]`

Set **database** as the project default (`ax.db`). Without `--yes`, prints a scan/plan only.

| Flag | Description |
|---|---|
| `--global` | Write to `~/.ax/config.json` instead of project `ax.json` |
| `--yes` | Import all candidates into `ax.db`, then switch the config, then **delete** `.agents/` / `.ax/policy/` markdown. When the import fails, the config and the files stay as they were |
| `--keep-files` | With `--yes`, import but leave markdown on disk |
| `--json` | JSON output |

```bash
ax policy storage database                # preview scan (no writes)
ax policy storage database --yes          # exclusive: DB is source of truth, files removed
ax policy storage database --yes --keep-files
```

#### `ax policy storage files [path]`

Set **files** as the project default source of truth (`.agents/` on disk).

| Flag | Description |
|---|---|
| `--global` | Write to `~/.ax/config.json` |
| `--yes` | Export every rule/skill from `ax.db` into `.agents/`, then switch the config. When the export fails, the config stays as it was |
| `--json` | JSON output |

```bash
ax policy storage files                   # preview
ax policy storage files --yes             # exclusive: files are source of truth
ax policy storage files --global
```

#### `ax policy storage set-item <id> <files|database> [path]`

Set a **per-item** storage override for one rule id or skill name (hybrid mode). When a rule and a skill share the name, the command refuses and asks for `rule:<id>` or `skill:<name>`.

| Flag | Description |
|---|---|
| `--keep-file` | When switching to `database`, keep the markdown/stub file on disk |
| `--json` | JSON output |

```bash
ax policy storage set-item utf8-no-bom database
ax policy storage set-item startup files
ax policy storage set-item mobile-first database --keep-file --json
```

### `ax policy enable <id> [path]`

![ax policy enable --help](/screenshots/cli-help-policy-enable.png)

Enable a rule or skill so matcher/preflight include it again. When a rule and a skill share the name, pass `rule:<id>` or `skill:<name>`; a bare name that matches both is refused. A name that is no rule or skill is looked up as an agent; `agent:<name>` names an agent directly. An enabled agent is written to `.claude/agents/<name>.md` when that file is absent or was written by Ax.

```bash
ax policy enable mobile-first
ax policy enable agent:spec-validator
```

### `ax policy disable <id> [path]`

![ax policy disable --help](/screenshots/cli-help-policy-disable.png)

Disable a rule or skill without deleting it (frontmatter `enabled: false` + DB column). As with `enable`, use `rule:<id>` or `skill:<name>` when both kinds share the name, and `agent:<name>` for an agent. A disabled agent keeps its file in `.agents/agents/`; the copy Ax wrote in `.claude/agents/` is removed.

A company rule (`~/.ax/global_policy/`) or a private user rule (`~/.ax/private_policy/`) is shared by every project on the machine. Disabling one turns it off in this project only: ax writes a disabled copy to the project's `.ax/policy-inactive/` (ignored by git) and leaves the shared file alone. `ax policy enable` removes that copy, so the shared rule applies here again. The same holds for skills.

```bash
ax policy disable mobile-first
ax policy disable company-review-checklist ~/work/web-app
ax policy enable company-review-checklist ~/work/web-app
ax policy disable agent:spec-validator
```

### `ax policy agents-dir [name] [path]`

![ax policy agents-dir --help](/screenshots/cli-help-policy-agents-dir.png)

Show or set the folder that holds on-disk rules and skills. The default suggestion is `.agents`. The value is `policy.agentsDir` in project `ax.json`. The name must be a single folder inside the project: paths, `..`, `.`, `.ax` and `.git` are refused, and such a value found in `ax.json` is ignored with a warning (ax uses `.agents` instead). When you set a new name and the old folder exists, ax renames it. `ax init` asks for this name when it is not saved yet.

```bash
ax policy agents-dir
ax policy agents-dir .agents
ax policy agents-dir team-policy
```

### `ax policy stack`

![ax policy stack --help](/screenshots/cli-help-policy-stack.png)

Opt-in language, framework, and CMS policy. Core rules and skills still come from `ax init`. Stacks install only their own files under `.agents/` and record the choice in `ax.json` (`policy.stacks`, `policy.stackDetect`) plus `.ax/stacks.lock.json`.

| Id | Depends on |
|---|---|
| `dotnet` | |
| `java` | |
| `react` | |
| `nextjs` | `react` |
| `angular` | |
| `vue` | |
| `php` | |
| `laravel` | `php` |
| `drupal` | `php` |
| `sitecore` | `dotnet` |
| `optimizely` | `dotnet` |
| `rust` | |
| `python` | |
| `go` | |
| `typescript` | |
| `javascript` | |
| `c` | |
| `cpp` | |
| `ruby` | |
| `swift` | |
| `kotlin` | |
| `dart` | |
| `svelte` | |
| `astro` | |
| `scala` | |
| `lua` | |
| `luau` | |
| `objc` | |
| `r` | |
| `pascal` | |

```bash
ax policy stack list
ax policy stack detect
ax policy stack apply dotnet react
ax policy stack status
ax policy stack upgrade
ax policy stack remove react
```

| Subcommand | Description |
|---|---|
| `list` | List the stack ids shipped with ax (`--json`) |
| `detect [path]` | Print the stacks detected in the project without writing anything (`--json`) |
| `apply [ids…] [path]` | Install stacks into project policy and record them in `ax.json` (`--force`, `--yes`, `--json`) |
| `remove <id> [path]` | Remove one stack's managed files when they still match the lock (`--json`) |
| `status [path]` | Compare installed stacks with the embedded catalog (`--json`) |
| `upgrade [path]` | Refresh files that still match the lock from the current catalog (`--json`) |

`apply` with no ids uses `policy.stacks`. When that list is empty it prints a detection proposal and, on a terminal, asks before writing. Pass `--yes` to apply the proposal without a prompt. `--force` overwrites files you edited. Files you changed are otherwise left in place.

`ax init` asks for stacks every time stdin is a terminal, including when the project was already initialized. Enter keeps the current set (or the detection on a first choice). `none` installs core policy only.

### `ax policy pack`

![ax policy pack --help](/screenshots/cli-help-policy-pack.png)

Per-project shared pack under `.ax/policy/shared/` for git team sync. Default export includes all packable (project + workspace) enabled items; company/private scopes and tags `local` / `noshare` are skipped.

#### `ax policy pack export [path]`

| Flag | Default | Description |
|---|---|---|
| `--tag` | `shared` | Default `shared` = all packable scopes; any other value filters by that frontmatter tag |
| `--out` | `.ax/policy/shared` | Pack directory |
| `--quiet` | | Suppress summary |

```bash
ax policy pack export
ax policy pack export --tag team
```

#### `ax policy pack import [path]`

Imports the shared pack into the local policy store, then refreshes **all** IDE bootstraps (Cursor, Continue, Claude, …) and refreshes the MCP config of IDEs that already have ax (limited to `agents.ides` in `ax.json` when saved). It never connects an IDE you left off.

| Flag | Description |
|---|---|
| `--pack` | Pack directory (default `.ax/policy/shared`) |
| `--force` | Overwrite conflicting local items without staging pending |
| `--quiet` | Suppress summary |

```bash
ax policy pack import
ax policy pack import --force
```

#### `ax policy pack status [path]`

```bash
ax policy pack status --json
```

#### `ax policy pack install [name] [path]`

Install a built-in pack into **project** scope (`.ax/policy/`), then import/re-index so MCP sees the new items. In **database** storage mode the install force-imports files into `ax.db` (not counts-only). Company/private scopes are not modified.

| Flag | Description |
|---|---|
| `--list` | List available built-in packs (no install) |
| `--force` | Overwrite existing rules/skills with the same id/name (use after upgrading to refresh expanded skill bodies) |
| `--json` | JSON output |

Built-in pack `azdo-fullstack` ships full Azure DevOps ticket-to-release **skills** (workflows + checklists) and matching **rules**. `azdo-code-review` requires Story scope, sibling-pattern checks, both bounds, and a named test per finding.

```bash
ax policy pack install --list
ax policy pack install azdo-fullstack
ax policy pack install azdo-fullstack --force
```

#### `ax policy pack zip [path]`

Build a portable `.ax-policy.zip` of selected **shareable** rules and skills (project/workspace, enabled). Private and disabled items are rejected.

```bash
ax policy pack zip --out team.ax-policy.zip --name "Team pack" --rules utf8-no-bom,english-only --skills startup
```

### `ax policy restore`

![ax policy restore --help](/screenshots/cli-help-policy-restore.png)

Preview or install a portable zip into `.agents/`. New items default to install. Conflicts default to skip (including when the local file is newer). Pass `--decisions` to skip a new item, overwrite a conflict, or merge selected hunks.

```bash
ax policy restore --preview team.ax-policy.zip
ax policy restore team.ax-policy.zip --decisions decisions.json
```

`decisions.json` maps `"rule:<id>"` / `"skill:<name>"` to `overwrite`, `skip`, `{ "action": "merge", "acceptHunks": [0] }`, or `{ "action": "merge", "hunks": [{ "index": 0, "take": "both" }] }` (`take` is `local`, `package`, `both`, or `none`). Preview JSON includes `newer` and each packed path may include `contentHash` (blake3). Missing decision keys: **new** → install (`overwrite`), **conflict** → skip. Invalid hunk indexes fail the restore. Accepted writes are recorded in the local hash-on-change revision log.

### `ax policy review`

![ax policy review --help](/screenshots/cli-help-policy-review.png)

Review what waits for approval: pack imports in the review queue (`.ax/policy/pending/`, when `policy.requireReview` is true) and rules and skills stored anywhere with `status: pending` in their frontmatter. A pending item is not matched until it is approved.

```bash
ax policy review list
ax policy review show mobile-first
ax policy review approve mobile-first
ax policy review approve skill:release-notes
ax policy review reject mobile-first
```

| Subcommand | Description |
|---|---|
| `list [path]` | List pending rules and skills: the review queue and every item marked `status: pending` where it is stored, each with where it waits (`review queue` or `pending in place: <path>`; `origin` `queue` or `inPlace` in `--json`). A pending file that cannot be parsed is reported on stderr with its path and the failing fields; the other items are still listed |
| `show <id> [path]` | Show a pending item and its diff against the active item, wherever it is stored (`.agents/`, another scope folder or the database) (`--json`). Use `skill:<name>` to pick the skill when a pending rule has the same id |
| `approve <id> [path]` | Move a queued item into active policy, or set an item pending in place to `status: approved` where it is stored. `rule:<id>` / `skill:<name>` picks the kind when a rule and a skill share the id |
| `reject <id> [path]` | Drop a queued item, or set an item pending in place to `status: rejected` (the file is kept and never matched) |

### `ax policy share`

![ax policy share --help](/screenshots/cli-help-policy-share.png)

Remote policy share sync from any git host (GitHub, GitLab, Azure DevOps, on-prem) or OneDrive / SharePoint. See [Remote Policy Share](/guides/policy-sharing/).

Config is stored in **`<project>/ax.json`** under the `"share"` key (per project only). `ax policy share config` shows it.

#### `ax policy share config [path]`

Show this project's share configuration (provider, import mode, URLs, `ax.json` path, last sync).

| Flag | Description |
|---|---|
| `--json` | JSON output |

```bash
ax policy share config
ax policy share config --json
ax policy share config ./services/api
```

The `--json` output reports `github.tokenSet` (`true` when a git API token is stored for `github.repoUrl`) and `github.tokenUnreadable` (`true` when the OS credential store refused to read it, for example while it is locked) and never the token itself. This field was called `github.hasToken` before; a script that reads `github.hasToken` must switch to `github.tokenSet`.

#### `ax policy share sync [path]`

Pull (and optionally push) rules, skills, and shared memory from the configured remote.

| Flag | Description |
|---|---|
| `--pull` | Pull from remote (default when neither flag is set) |
| `--push` | Push local pack to remote (OneDrive, git, or GitLab `/api/v4` — see [Remote Policy Share](/guides/policy-sharing/)) |
| `--json` | JSON sync status |

```bash
ax policy share sync
ax policy share sync --pull
ax policy share sync --push
ax policy share sync --pull --push
ax policy share sync --json
```

---

## Authentication

![ax-admin Usage: plan limits according to Claude, the same week in ax's tokens, and the top threads](/screenshots/ax-admin-detail-usage-limits.png)

### `ax auth microsoft`

![ax auth microsoft --help](/screenshots/cli-help-auth-microsoft.png)

Microsoft device-code sign-in for OneDrive / SharePoint policy share. Works out of
the box using a built-in Microsoft public client — no Azure app registration
needed. Set `AX_MS_CLIENT_ID` only to override with your own Azure AD app (e.g.
tenants that block first-party app consent). Tokens stored in `~/.ax/auth/microsoft.json`.

#### `ax auth microsoft login`

Start interactive device code flow — open the verification URL and enter the code shown in the terminal.

```bash
ax auth microsoft login

# optional: use your own Azure AD app instead of the built-in default
export AX_MS_CLIENT_ID="xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx"
ax auth microsoft login
```

#### `ax auth microsoft logout`

Clear stored Microsoft tokens.

```bash
ax auth microsoft logout
```

#### `ax auth microsoft status`

Show whether you are signed in and which account is active.

| Flag | Description |
|---|---|
| `--json` | JSON output |

```bash
ax auth microsoft status
ax auth microsoft status --json
```

---

## Hidden / internal commands

![ax serve --help](/screenshots/cli-help-serve.png)

Not for daily use — invoked by agents, installers, or upgrade helpers.

| Command | Purpose |
|---|---|
| `ax serve --mcp` | Stdio MCP server (agent-launched) |
| `ax serve --mcp --daemon` | Background MCP daemon |
| `ax prompt-hook` | Claude `UserPromptSubmit` hook (stdin JSON): rules and skills for the prompt, where work was left (first prompt of a chat) and earlier work on the prompt |
| `ax read-guard --ide <ide>` | Pre-tool hook that redirects whole-file reads and symbol searches to the graph (stdin JSON) |
| `ax turn-hook start\|response\|end` | Cursor `beforeSubmitPrompt` / `afterAgentResponse` / `stop` and Claude `UserPromptSubmit` hook that writes [per-turn memories](/guides/memory/#per-turn-memories) (stdin JSON, prints nothing) |
| `ax watchdog-child` | MCP liveness watchdog child |
| `ax upgrade-apply` | Windows upgrade swap helper |

---

## Specifications and plans

![ax-admin: Specs & plans](/screenshots/ax-admin-page-policy-specs.png)

`ax spec <id>` prints the stored body (`id` or `id@version`). Specifications and plans can also be stored as separate rows. That hierarchy stays off until you turn it on, and turning it off restores the flat list and the previous capture path. Rows already written stay. Nothing is dropped.

When a turn finishes, each changed `docs/specs/*.md` or `docs/plans/*.md` file is stored as a draft. `docs/specs/<id>/SPEC.md` belongs to spec `<id>`. The Markdown copy of an existing spec, such as the `SPEC.md` written on approval, is compared with the approved body instead of being stored as another spec. A body equal to the latest revision adds no draft, and a changed file binds the session only when it has no spec yet. Trailing newlines are ignored when bodies and the Markdown copy are compared.

Preflight also scans the IDE plan folders. A session named in a plan file, and the live session for the newest plan in `~/.cursor/plans`, are bound to that plan only when the session has no spec yet or was bound by an earlier scan. A spec bound by a capture or an edit in the session stays bound.

A plan file's spec id is the slug of its file name. When another plan file already has that id, such as `plan.md` in a second project, the new file's id gets the first 8 hex digits of its path's SHA-256 (`plan-1a2b3c4d`). A file keeps its id when it changes later. Spec ids from a plan request or another file path are a slug of at most 48 characters; a longer one is cut and gets the 8-digit hash of the full text, so two requests that start the same stay two specs. A scan reads at most 400 plan files.

```bash
ax spec billing-spec
ax spec-flag
ax spec-flag off
```

`ax spec-flag` with no value prints the flag. `on` and `off` set it. A JSON object such as `{"enabled":false}` is also accepted.

While the flag is on, finished plan capture does not invent a parent spec. Those ids are listed by:

```bash
ax spec-review
```

Create a spec and its first plan in one request. The argument is the JSON body of `POST /api/specs/with-plan`. An empty plan is rejected. Repeating the same spec, plan, session, and turn returns the first pair.

```bash
ax spec-create '{"projectId":"ax","specId":"billing","specTitle":"Billing","specBody":"Charge the recorded amount.","planId":"ledger","planTitle":"Ledger","planBody":"Record the ledger.","sessionId":"session-1","turnId":"turn-1"}'
```

The same JSON contract is used by the HTTP routes and the MCP tools.

```bash
ax spec-plan '{"projectId":"ax","specId":"billing","planId":"ledger-alt","planTitle":"Other ledger","planBody":"Record it another way.","sessionId":"session-1","turnId":"turn-2"}'
ax spec-revise '{"planId":"ledger","basedOn":1,"body":"Record the ledger, then check the total.","sessionId":"session-1","turnId":"turn-3"}'
ax spec-amend '{"specId":"billing","basedOn":1,"body":"Charge the recorded amount, then reconcile.","sessionId":"session-1","turnId":"turn-2"}'
ax spec-link '{"sessionId":"session-1","specId":"billing"}'
ax spec-select '{"workstreamId":"ws-1","planId":"ledger","planVersion":1,"sessionId":"session-1","turnId":"turn-1"}'
ax spec-compare '{"planId":"ledger","left":1,"right":2}'
ax spec-tree '{"projectId":"ax"}'
ax spec-provenance '{"planId":"ledger","version":1}'
ax spec-policy '{"artifactKind":"spec","artifactId":"billing","policyRevisionId":1}'
ax spec-compatibility '{"selectionId":"ws-billing:ledger:1:session-1:turn-1"}'
```

`ax spec-import` stores a specification that has no plan yet, as a draft that needs a plan.

`ax spec-classify` records an owner decision that documents are specifications or plans. Pass either `ids` or `allPlanMode` (every document with a plan-mode revision). Each call adds rows, and earlier classifications stay as history. Specs & Plans lists a document by its newest classification and keeps the detected kind as `detectedKind`.

Both commands have HTTP routes. There is no MCP tool for them yet.

```bash
ax spec-import '{"projectId":"ax","specId":"billing-rules","specTitle":"Billing rules","specBody":"Round to cents.","sessionId":"session-1","turnId":"turn-1"}'
ax spec-classify '{"allPlanMode":true,"docType":"spec","actor":"owner","reason":"These plan-mode documents are specifications."}'
```

Approving a new spec body marks selections of plans written against the previous spec hash as `compatibility_review_required`. Selecting a plan revision later gets the same mark when that revision was written against another spec body than the approved one. An edited plan revision keeps the spec revision its parent was written against. Other specs are left alone, and the plan text is not rewritten. `ax spec-compatibility` records that the selection was checked. Revising a spec id that does not exist returns `missing spec`.

`ax spec-policy` records which policy revision applies. A `body` field is rejected. The stored link has the revision id and content hash, not the rule text. Sending the same link again keeps the one row.

A stale `basedOn` on `ax spec-revise` or `ax spec-amend` comes back as an error containing `conflict`, with `base` (the revision you named), `head` (the current revision), and `incoming` (the body that was not stored). Nothing is merged. An empty spec body is rejected. Approval reads the member's role. A `roles` field in the JSON is ignored. The command binds the active owner and forces the actor to be human, so it only runs in an interactive terminal: it shows what will be approved and in whose name, and records the approval only after you type `approve`. Run without a terminal (an agent's shell tool, a script, a pipe), it is refused before anything is read. The full ax, which is no longer released, can also approve in its Command Center; see [Command Center](/guides/command-center/).

```bash
ax spec-approve '{"projectId":"ax","artifactKind":"plan","artifactId":"ledger","version":1,"reason":"Ready to build."}'
```

The Command Center of the full ax serves the same operations over HTTP. Headless ax has no such routes; use the CLI commands.

| Route (full ax only) | CLI |
|---|---|
| `POST /api/specs/with-plan` | `ax spec-create` |
| `POST /api/specs/alternative-plan` | `ax spec-plan` |
| `POST /api/specs/import` | `ax spec-import` |
| `POST /api/specs/classify` | `ax spec-classify` |
| `POST /api/specs/plan-revision` | `ax spec-revise` |
| `POST /api/specs/spec-revision` | `ax spec-amend` |
| `POST /api/specs/session-link` | `ax spec-link` |
| `POST /api/specs/plan-selection` | `ax spec-select` |
| `POST /api/specs/plan-compare` | `ax spec-compare` |
| `POST /api/specs/tree` | `ax spec-tree` |
| `POST /api/specs/provenance` | `ax spec-provenance` |
| `POST /api/specs/member-approval` | `ax spec-approve` |
| `POST /api/specs/flag` | `ax spec-flag` |
| `GET /api/specs/review` | `ax spec-review` |
| `POST /api/specs/policy-link` | `ax spec-policy` |
| `POST /api/specs/compatibility` | `ax spec-compatibility` |

`GET /api/specs` stays the flat list while the flag is off. While the flag is on it returns the hierarchy and does not import legacy plan files. Failures use `{ "ok": false, "error": "..." }`.

### Replay references and runs

![A run open](/screenshots/ax-admin-page-agent-runs-open.png)

These commands belong to the measurement of context replay: giving a later run the context of an earlier turn and comparing the result. They print JSON and exit non-zero on a failure. A replay run's score stays `not_tested` until it is measured, and the pilot commands do not pass or fail a release gate.

| Command | What it does |
|---|---|
| `ax replay-reference '<json>'` | Parse a replay reference and print its session, turn, agent and provider chat id. An id the reference does not carry is not invented |
| `ax replay-run <manifest-id>` | Start a replay run from a sealed context manifest and print its receipt |
| `ax replay-status <run-id>` | Print a stored replay run receipt |
| `ax replay-pilot-prepare <dir>` | Create the pilot folders, one per arm, and `frozen-task.json` in `<dir>` |
| `ax replay-pilot-score <dir>` | Score a pilot bundle in `<dir>` with the fixture adapter |

To run an agent run again, see [`ax run replay`](#agents-schedules-workflows-and-runs).

## Agents, schedules, workflows and runs

![ax policy import --from-host copilot --dry-run: a Copilot agent found in .github/agents](/screenshots/cli-policy-import-host.png)

Full guide: [Agents, schedules and workflows](/guides/agent-orchestration/). Agent orchestration is an optional module and is off until `ax settings set orchestration.enabled=true` (or ax-admin, Settings > Optional modules). While it is off, every command that starts or changes work is refused; reading and stopping work on what is stored, and nothing is created.

### The orchestration service

![ax mcp remote serve --help: the server a cloud deploy runs](/screenshots/cli-help-mcp-remote-serve.png)

With the module on, the service runs inside `ax mcp remote serve` and `ax server run`; no command is needed. For diagnostics:

```bash
ax worker status                 # is the service running, in which process, last heartbeat
ax worker health                 # can runs execute here: every part of the health model
ax worker health --json          # the health model, the same as MCP `health`
ax schedule serve                # the service in the foreground; stands by while another process runs it
ax schedule serve --once         # one pass of every part, then exit (refused next to a running service)
```

### `ax settings`

![ax settings --help](/screenshots/cli-help-settings.png)

The project settings and the machine settings of the optional modules, with the same engine and the same keys as the `ax_settings` MCP tool.

```bash
ax settings get [--json]                                  # every value; machine settings are marked
ax settings set orchestration.enabled=true                # one or more KEY=VALUE
ax settings set orchestration.maxConcurrency=2 orchestration.defaultRuntime=claude
ax settings set orchestration.project.enabled=false       # this project only
```

A value that parses as JSON (`true`, `3`, `null`) is that value; anything else is text. One refused value saves nothing, and the error names the key. Machine keys are written to `~/.ax/config.json`, project keys to `ax.json` and `.ax/ship.toml`. Each file is replaced atomically and keeps its other keys. A process started by an agent run cannot change `orchestration.*`.

### `ax agent`

Agent definitions, vendor files and manual runs. `economics` and `optimize` are the Pi reports described above.

```bash
ax agent create reviewer.yaml
ax agent list --json
ax agent show reviewer --resolved --vendor claude
ax agent update reviewer reviewer.yaml
ax agent clone reviewer reviewer-strict
ax agent validate reviewer.yaml                     # the checks of a save; nothing is stored
ax agent preview reviewer --prompt "Review the last commit"
ax agent preview --file draft.yaml --vendor claude --json
ax agent validate draft.md                          # a policy agent file (--- frontmatter, then the body): the checks its save makes
ax agent preview --file draft.md --prompt "Review it" # a policy agent file, as the admin editor sends its draft
ax agent context-options --json                     # rules, skills, specs, plans and memory tags to select
ax agent export reviewer --out reviewer.yaml
ax agent import reviewer.yaml
ax agent import .claude/agents/old.md --vendor claude
ax agent history reviewer
ax agent restore reviewer 1
ax agent restore reviewer 1 --based-on 4           # refused with conflict when another version is stored
ax agent enable reviewer
ax agent disable reviewer
ax agent archive reviewer
ax agent unarchive reviewer
ax agent delete reviewer
ax agent override helper override.yaml
ax agent sync --vendor claude --agent reviewer --dry-run
ax agent migrate --dry-run
ax agent migrate
ax agent migrate --rollback
ax agent templates
ax agent install website-maintainer --with-schedule
ax agent install website-maintainer --id site-bot  # under a chosen id
ax agent run reviewer --prompt "Review the last commit"
```

`ax agent run <id> --workspace DIR` runs the agent in a folder you name instead of the project folder: ax makes `DIR` a Git worktree of the project, at `--base <commit>` or at the project's head, and keeps it after the run, so the result can be read and compared there. `DIR` must be new or empty, the base must be a commit of this repository, and a project without Git is refused; in each case the run ends `failed` with the reason and nothing is written to `DIR`. `--context none` gives the run the prompt alone; `--context latest` (the default) adds the ax context of today's policy and memory. Both options need a run that executes here, so they do not go with `--no-wait`. A run starts the agent's runtime and is billed by it.

![ax agent run --help with the workspace, base and context options](/screenshots/cli-agent-run.png)

```bash
ax agent run reviewer --prompt "Review the last commit" --workspace ../review-run --base 3f1063eb
```

A project agent is the policy file `.agents/agents/<id>.md`; these commands write that file. `validate` makes every check of a save (references, the parent chain, narrowing) and names an unknown key with its section (`permissions.colour`). `preview` shows an agent, or a definition file that is not stored, as it would run: the merged fields and the layers that set each one (`origins`), the context built for `--prompt` by the function a run uses, each restriction with whether the vendor enforces it, the cost bound the queue would reserve, and what keeps a run from starting. It runs nothing and checks no sign-in. `ax agent sync --vendor claude` runs policy export, the one writer of `.claude/agents`. `ax agent migrate` moves agents that an older build kept in its own tables into policy files: `--dry-run` lists each agent as `imported`, `merged` or `conflict` and writes nothing, a run writes a backup to `.ax/backups/` first, and `--rollback` restores the last backup. `--json` prints the report.

### `ax schedule`

![ax schedule --help](/screenshots/cli-help-schedule.png)

```bash
ax schedule create nightly.yaml
ax schedule create nightly.yaml --create          # refused with exists when the id is taken
ax schedule list                                  # state and the planned next fire of each
ax schedule list --json                           # each with nextFire {at, overdue} or null, and nextFireError
ax schedule show nightly-review
ax schedule update nightly.yaml
ax schedule update nightly.yaml --based-on 3      # refused with conflict when another version is stored
ax schedule update deploys.yaml                   # refused when it would switch a stored schedule between an agent and a workflow
ax schedule preview nightly.yaml                  # the checks of a save (its workflow or agent exists too) and the next fire times; nothing is stored
ax schedule preview nightly.yaml --count 30       # --count 1 to 100, default 10
ax schedule duplicate nightly-review nightly-copy # a paused copy; refused with exists when the new id is taken
ax schedule next nightly-review --count 10        # UTC and the schedule's clock; --json gives milliseconds
ax schedule upcoming                              # every active cron, interval and once schedule, next 7 days
ax schedule upcoming --days 30 --id nightly-review --json   # with unplanned: [{scheduleId, error}]
ax schedule resume nightly-review
ax schedule pause nightly-review
ax schedule trigger nightly-review
ax schedule trigger nightly-review --request-id deploy-42   # the same id again returns the first run
ax schedule history nightly-review --limit 50
ax schedule history nightly-review --json         # {id, runs, workflowRuns, lastFire}, as the remote scheduleHistory
ax schedule delete nightly-review
ax schedule serve
ax schedule serve --once
ax schedule serve --allow-replica
```

`list` and `show` print each schedule's state and its planned next fire, the first time `next` lists: on the schedule's clock, with the overdue note when it passed without a fire and still fires, so a stored time more than 90 seconds late that the missed policy skips is not shown. An enabled `once`, cron or interval schedule with no fire time left (a `once` that fired, a cron or interval whose next time would fall after its `endAt`, also while that end is still ahead) is `finished` with `next none left`; an event, startup or manual trigger reads `next none of its own`. A schedule whose next fire cannot be worked out (a stored zone or cron expression that no longer parses, saved before a check that refuses it now) is still listed, keeps its `active` or `paused` state and reads `next fire cannot be worked out: <error>`; it is never `finished`. `--json` adds `nextFire` (`{at, overdue}`, or `null` when none is left or it cannot be worked out) and `nextFireError` (that error, or `null`), as the remote `schedules` and `scheduleShow` do, and keeps the stored `nextRunAt`. `show` prints the schedule in words (trigger, overlap, missed, clock changes, window), its last fire attempt since it was last changed or resumed (`started`, `skipped`, `refused`, `missed`, `cooldown`, `rate_limited` or `expired`, with the reason, at the time on the schedule's clock) and the stored body. A `refused` last fire adds the sentence the admin shows, with what to do: *Not firing: agent `helper` is disabled — enable it or pause this schedule*; `--json` carries it as `lastFire.notFiring`. `history` lists the runs the schedule created and its last fire, and for a schedule that starts a workflow the workflow runs it started (*workflow run <id> <state> <time>*), read by the schedule's id so another schedule of the same workflow does not push them out; `--json` gives `{id, runs, workflowRuns, lastFire}`. `preview` and `next` take `--count` from 1 to 100. For an active schedule, `next` starts from the time the scheduler fires next, as `upcoming` does, so an interval counts from when it was resumed or last fired, not from when you ask. A stored time that passed without a fire (ax or the scheduler was not running, or the kill switch was on), and that the missed policy still fires, comes first with *(overdue: passed without a fire; the scheduler fires it on its next pass once it runs)*: a `once` schedule's time always, the last passed time with `runOnce`, up to `catchUpLimit` of them with `catchUp`, none with `skip` or `reschedule`; a time less than 90 seconds late is listed and fires whatever the policy. The times after it are the ones the scheduler stores after that pass. `--json` stays the list of milliseconds; an overdue time is one before now. A paused schedule's first time is the one resuming it now would store: a `once` whose time passed and that never fired is that time, marked *(overdue: passed without a fire; it fires when the schedule is resumed)*, since no pass fires it while it is paused and resuming fires it at once; any other schedule counts from now. The times after it follow, and `list` and `show` read the same first time. A schedule whose next fire cannot be worked out reads so also while its stored next time is still ahead: the scheduler's pass at that time could not plan it either and pauses it. A `once` fires only between its `startAt` and `endAt`: a save of a `once` whose time lies before `startAt` or after `endAt` is refused (*the once time must lie between Starts at (startAt) and Ends at (endAt)*), and such a `once` stored before that check is never planned or fired, not on resume either; enabled, it is `finished`. `upcoming` takes `--days` (default 7, at most 366) and `--id` (repeat it for more schedules), lists no overdue time (it starts from the times `next` lists after one), lists at most 500 times and marks a time where the zone's offset changed. Each line names what the fire starts, as `list` does: *agent helper*, or *workflow review* for a schedule that starts a workflow; `--json` gives that entry `workflow`. An enabled schedule whose fire times cannot be worked out does not fail the answer: the others are listed, and it is named on a line of its own, *Not planned: nightly: its next fire time cannot be worked out: <error>*; `--json` carries these as `unplanned: [{scheduleId, error}]` (empty when every schedule can be planned), as the remote `scheduleUpcoming` does. A schedule names an `agent` or a `workflow`; `trigger` of a workflow schedule prints the workflow run it started (see [Schedule a workflow](/guides/agent-orchestration/#schedule-a-workflow)). Without `--request-id`, triggers of one schedule in the same 2-second window are one run. New and duplicated schedules start paused; a new schedule's missed policy is `runOnce`. See [Schedule an agent](/guides/agent-orchestration/#schedule-an-agent).

### `ax workflow`

![ax workflow --help](/screenshots/cli-help-workflow.png)

```bash
ax workflow validate flow.yaml                    # every problem at once, on its node
ax workflow validate flow.yaml --json             # {valid, order, problems}
ax workflow create flow.yaml
ax workflow create flow.yaml --create             # or --based-on <version>
ax workflow list
ax workflow show review-flow                      # definition, version and problems now
ax workflow history review-flow                   # revisions, oldest first
ax workflow restore review-flow 2 --based-on 3    # version 2 written again as a new version
ax workflow delete review-flow                    # refused while a run of it is active or a schedule starts it
ax workflow run review-flow --input "the last commit"
ax workflow run review-flow --inputs '{"target": "main", "depth": "full"}'   # declared inputs
ax workflow status <workflow-run-id>
ax workflow approve <workflow-run-id> gate
ax workflow reject <workflow-run-id> gate --reason "not before the release"
ax workflow retry <workflow-run-id> build         # a failed, blocked or cancelled node
ax workflow cancel <workflow-run-id>
ax workflow runs review-flow                      # its runs, newest first
ax workflow runs review-flow --limit 100          # 1 to 500, default 20
ax workflow templates
ax workflow template install sign-off --new-id release-gate
ax workflow template install website-maintainer   # needs its agents; stores its two schedules paused
```

`validate` lists every problem of the file at once, each on its node or edge (a node that cannot be read, such as one without `agent` or `secs`, is a problem on that node for each part that cannot be read, `needs`, `when` or the rest; what of it reads and the other nodes are still checked, and what depends on its output or on `needs` it cannot read once it reads): references, required settings and bounds (an agent node's `prompt` is not empty, a wait node's `secs` 1 to 604800, `retries` 0 to 5), connectivity (in a graph of more than one node, a node that needs none and that none needs), cycles, mappings and guards (ancestors only, declared output fields), unknown keys with their path (`unknown key: nodes[2].colour`), and for each agent node its agent: it exists, is enabled and not a template, the runtime of its vendor is ready here, it holds the grants a run needs on that runtime, and the node's options do not widen the agent's limits. It exits with an error when there is a problem. `create` makes the same checks and stores nothing while one is left; JSON and YAML give the same canonical form (comments and key order are not kept). `show` reads a stored workflow leniently: keys ax does not know are left out and listed, and `problems` says what `validate` finds in it now, for instance an agent that was disabled since. `history` and `restore` are the workflow's revisions, as `ax agent history` and `ax agent restore` are an agent's; a restore is checked as a save. `template install` stores a template as a new workflow, checked as a save, with the template's schedules stored paused (renamed after `--new-id`); it is refused while an agent the template runs does not exist, and a taken workflow or schedule id is refused with `exists` before anything is stored. `reject` fails a waiting approval node with the reason (at most 2000 characters; a longer one is refused). `retry` makes a new attempt of a failed, blocked or cancelled node, opens its skipped or cancelled dependants again and lets the workflow run go on; it is refused while the run of the node's previous attempt, or of a dependant it would open again, is still stopping. `runs` was `history` before this release. `--inputs` takes a JSON object with the values of the workflow's declared `inputs`; a missing required input, a wrong type or an undeclared input refuses the run and names the input. `--input` is the text of `{{input}}`, the remote `workflowStart`'s `input`. The workflow body format (inputs, output schemas, mappings, guards, node options, approval timeouts, `layout`) is described in the [guide](/guides/agent-orchestration/#workflows). `--create` and `--based-on` are the admin's `create` and `basedOn`. Without them a save creates or changes whatever is stored. `show`, `history` and `templates` take `--json`: the object the remote `workflowShow` gives, and for `history` and `templates` a bare array of the revisions or templates (the remote `workflowHistory` and `workflowTemplates` wrap it as `revisions` and `templates`). `status` only reads the stored state, as the remote `workflowRun` does, and prints each node's stored state; `status --json` also gives each node's `liveState` (`queued`, `approval-required`, or the node's state, among them `blocked` with its reason), `attempt` and `retriesUsed`; the orchestration service (`ax schedule serve`) moves a workflow run on.

### `ax audit`

![ax audit --help](/screenshots/cli-help-audit.png)

```bash
ax audit                  # the orchestration audit trail, newest first
ax audit --limit 200 --json
```

Each entry names who (`actor`), what (`action`, `subject`) and when (`at`, milliseconds since the epoch). Details were redacted when they were written. The admin's Audit trail page reads the same entries.

### `ax run`

![ax run --help](/screenshots/cli-help-run.png)

```bash
ax run list --agent reviewer
ax run list --event <event-id>                    # the agent runs an event started
ax run list --correlation <correlation-id>        # the agent runs of one chain of events (a workflow run's id for the chain inside it)
ax run list --limit 100                           # 1 to 500, default 20
ax run list --state completed --from 2026-11-01 --to 2026-11-30   # filtered by the server; UTC days, --to takes in its whole day
ax run list --trigger schedule --vendor claude --query "exit 1"   # trigger kind, vendor, text in the id, agent or reason
ax run list --cursor <next-cursor>                # the next, older page
ax run show <run-id>                              # revision, runtime, model, trigger, cost with its kind, blocking reason, snapshot
ax run logs <run-id> --follow
ax run logs <run-id> --after-seq 120 --limit 500  # the output a page at a time
ax run cancel <run-id>
ax run retry <run-id>
ax run approve <run-id>
ax run snapshot <run-id>
ax run budget --max-cost-per-day 10 --max-runs-per-day 50 --per-run-default 2
ax run budget --scope agent --target reviewer --period week --max-cost 5
ax run budget --scope agent --target reviewer --period week --remove
ax run budget                                     # each limit's kind, used and remaining; the cost per agent
ax run budget --json                              # the same as MCP `limits`
ax run kill-switch on
ax run replay <run-id> --mode original
ax run replay <run-id> --accept-unenforced     # accept, for this replay, what the runtime cannot enforce; no push or deploy
ax run diff <run-id> <replay-id>
ax run prune                                      # the retention that applies (90 and 365 days by default)
ax run prune --days 30                            # logs, snapshots and output of runs that ended over 30 days ago, now
ax run prune --run-days 400                       # finished run rows and their events, now
ax run prune --auto-days 30 --auto-run-days 730   # change the automatic retention; 0 turns one off
```

`replay` runs a new run with the context of the first (`--mode original`, the default) or of the agent as it is now (`--mode latest`), without push or deployment permission and without the agent's grants. On a runtime that cannot enforce the agent's restrictions it is blocked unless `--accept-unenforced` accepts that for this replay (operators only, audited); the replay then also gets the variables the agent holds `env:` grants for, and push and deployment stay off. Without `--no-wait`, `ax agent run` and `ax run replay` execute the run in this process, and are refused on a replication Replica or where the role cannot be read. With the module off, a read of a store that an older ax wrote shows what is stored; nothing is created or upgraded while it is off.

`prune` prints the retention that applies as JSON: `automaticAfterDays` (logs, snapshots and output; 90 unless set), `automaticRunsAfterDays` (finished run rows with their state changes, logs, ledger rows and finished workflow runs; 365 unless set), `retention` with whether each was set, and `audit` (never pruned automatically). The service prunes by itself at most once an hour. `--days` and `--run-days` prune now and add `pruned` and `prunedRuns` with what was removed.

`budget` sets the orchestration limits, which are stored in the budget settings (`orchestrationLimits` in the project's `ax.json`; `installation` limits in `~/.ax/config.json`). Without `--scope` it sets this project's limits: `--max-runs-per-day`, `--max-cost-per-day`, `--max-cost-per-month` (per calendar month in UTC; `--max-cost-per-30-days` is its name from before), and `--per-run-default`, the amount reserved for a run whose agent sets no `budget.maxCostUsd` (it wins over the machine's `orchestration.defaultMaxCostUsd`); `--clear` removes the project's limits. With `--scope project|agent|schedule|workflow|vendor|installation`, `--target <id>` (for agent, schedule, workflow and vendor) and `--period day|week|month` it sets one limit with `--max-runs`, `--max-cost` and `--per-run-default`, replacing the one with the same scope, target and period; `--remove` removes it and `--clear` removes every limit of the scope. Periods are UTC calendar periods (the week is the ISO week). Every limit that applies to a run binds it, and a refusal names the narrowest one with its numbers. It then prints each limit with its kind (`hard`: checked before the run with a reservation; `estimate`: the per-run cost cap, checked after the run), what is used and what remains, and the cost of each agent over every attempt, with runs of unknown cost as `unknown (N runs)`. `--json` prints the whole report, the same as MCP `limits`: `limits` (each with `scope`, `target`, `period`, `maxRuns`, `maxCostUsd`, `perRunDefaultUsd` and `source`), `source` (`settings`, `none` or `unreadable`), `errors` (each `file`, `raw`, `error`) for entries that cannot be read, `usage` (each with `scope`, `target`, `period`, `periodStart`, `periodEnd`, `kind`, `used` and `remaining`) and `agents`. The report has no top-level `maxRunsPerDay`, `maxCostPerDayUsd` and `maxCostPer30DaysUsd` any more; read them from `limits`. Limits that cannot be read are shown, not an error, and every run waits for approval until `--clear` removes them or the file is fixed. While the module is on, the first `budget` moves the limits an older build stored into the settings once (see the guide). `approve` and `retry` check the budget again: one that would pass a limit makes the run `budget_exceeded`, and one under a cost limit with nothing to reserve is refused with what to set.

`list` shows the newest runs, 20 unless `--limit` says otherwise. Every filter is applied by the server before the limit, so a run that is not among the newest is still found: `--state` (one run state), `--trigger` (`manual`, `schedule`, `event`, `workflow`, …), `--agent`, `--vendor`, `--from` and `--to` (milliseconds since the epoch or a UTC date `YYYY-MM-DD`; `--from` is the day's start, `--to` takes in the whole day) and `--query` (text in the run's id, agent or reason, without wildcards). When more runs match, `next page: --cursor <cursor>` is printed (to stderr with `--json`, whose output stays a list); pass it as it came to read the next, older page. `show` prints the run with its agent revision, runtime and model, trigger and its reference, cost with its kind, the reason it is blocked and its snapshot (the manifest id and hash); `show --json` prints that detail as one object (`run`, `events`, `blockingReason`, `snapshot`), not the bare run. `logs --after-seq N --limit M` prints at most M lines after line N and, when more follow, `more output: --after-seq <n>` on stderr. `--limit` on `ax run list`, `ax schedule history`, `ax workflow runs` and `ax event list` (default 20) and on `ax audit` (default 50) takes 1 to 500, as the remote `ax_orchestration` takes `limit`: a value outside is held to the nearest, so `--limit 0` lists one entry and `--limit=-1` lists one, not every entry.

### `ax event`

![ax event --help](/screenshots/cli-help-event.png)

```bash
ax event types                                    # the 8 types ax records, with their source, and the custom rule
ax event emit custom.deploy --payload '{"env":{"name":"prod"}}' --source ci --key abc123
ax event list
ax event list --type custom.deploy --outcome rate_limited --limit 50
ax event list --correlation <correlation-id> --from-run <run-id> --json
ax event list --from-run 3f9a1c2e                 # the first 8 or more characters of an id
ax event show <event-id>
```

`emit` records an event of a custom type `custom.<name>` from outside ax. `run.*`, `git.*`, `spec.*`, `plan.*` and `memory.*` are reserved for ax and refused, and so is any other type, since no trigger can name it. `--source` (default `cli`) is 1 to 64 of A-Z, a-z, 0-9 and `. _ : @ / -`, stored as given and shown as `external: <source>`. A second event with the same `--key` is the first one; a key never matches an event ax records itself. `list` prints each event with its source label, depth, correlation id and what came of it per schedule (*2 schedules: 1 started, 1 cooldown*). `--outcome` takes an outcome a schedule recorded: `started`, `skipped`, `pending`, `debounced`, `cooldown`, `rate_limited`, `expired`, `self_trigger`, `too_deep`, `outside_window` or `refused`. `--correlation` and `--from-run` take an id or its first 8 or more characters, as the admin shows ids; a shorter value is refused. `show` prints the payload and one row per listening schedule with its outcome and reason. The reason of a `started` row names its run (*run <id> is …*, or *workflow run <id> of workflow <w> is …* for a schedule that starts a workflow); a row whose reason does not name its run, such as an agent schedule's `skipped`, gets *(run <id>)* after it. `--json` gives each row's `runId`, and `agent` or `workflow`. See [Events](/guides/agent-orchestration/#events).

### `ax vendor` and `ax worker`

![ax worker --help](/screenshots/cli-help-worker.png)

```bash
ax vendor list
ax vendor detect          # every catalog CLI and matrix vendor; --json for versionError, note
ax vendor readiness       # installed, runtime here, runnable, matrix state; authentication is not checked
ax vendor capabilities claude
ax vendor validate claude .claude/agents/reviewer.md
ax worker status
ax worker health          # ready or not, and why; --json for the health model
```

`ax worker health` reads the one health model that MCP `health`, the `health` of MCP `overview` and the admin's Overview read: the module; the service from its lease (owner, host, heartbeat age); the heartbeat of each component the lease holder reported (scheduler, events, workflows, maintenance, workers) with its age and failures in a row; the runtimes found (detection reused for a minute); the database (schema step, busy errors this process met since it started, the size of the `-wal` file, the last integrity incident); and the queue depth, active, waiting and blocked runs as SQL counts over every run. It says `ready` only when every part holds and names each one that does not. With the module off only the module is read: no database is opened and no runtime is detected.

## Quick reference

![ax remember and ax recall in a terminal](/screenshots/cli-memory.png)

```bash
# Lifecycle
ax init [path]
ax sync --watch
ax status --json

# Graph
ax explore "auth flow" --json
ax query UserService --kind class
ax callers handleRequest
ax path handleRequest saveUser
ax cycles

# Architecture insights
ax insights --json
ax validate --ci
ax report --out AX_REPORT.md
ax export graph-html --out graph.html

# Memory
ax remember "we picked X because Y" --kind decision
ax recall "why X"
ax capture-git

# Git / ship
ax diff --base main --json
ax test-impact --base main
ax ship --evaluate

# Specifications
ax spec billing-spec
ax spec-flag
ax spec-review

# Policy
ax policy storage status
ax policy match "deploy" --file src/app.ts
ax policy capture "always validate input"
ax policy share sync
ax auth microsoft status

# Upgrade (full ax only)
ax upgrade
ax upgrade --local
```

## `ax admin`

The visual interface, ax-admin, served by headless ax itself. It manages a remote Ax through that environment's remote MCP address and serves its interface on this computer only. There is nothing else to install. A headless build made without the `admin` feature does not have the command. See [`ax admin` in headless ax](/guides/remote-admin/#ax-admin-in-headless-ax).

```bash
ax admin
```

```bash
ax admin --port 0 --no-open
```

```bash
ax admin connections
```

```bash
ax admin version
ax admin prepare
```

![ax admin in a terminal: the version, the saved connections and the options](/screenshots/cli-admin.png)

| Option or command | Meaning |
|---|---|
| `--port N` | Loopback port for the interface (default 7080; `0` picks a free port and prints it) |
| `--no-open` | Do not open the browser |
| `--allow-sleep` | Let the computer sleep as usual while the interface runs (also `AX_ADMIN_ALLOW_SLEEP=1`) |
| `--verbose` | Log the interface's own debug diagnostics to standard error (default: warnings and errors). `AX_ADMIN_LOG` takes a full filter |
| `ax admin connections` | List saved connections: name, address and kind of credential. Never keys |
| `ax admin version` | Print the version of the interface in this `ax`, and the SHA-256 of the interface archive it was built for |
| `ax admin prepare` | Download and check the interface of this `ax`, then stop. The update in AX Admin runs it on the new `ax` before it restarts. In `ax-admin` it only says the interface is built in |

`AX_ADMIN_HOME` selects the folder that holds `connections.json` (default `~/.ax-admin`).

ax holds the server and not the pages. On the first start `ax admin` downloads `ax-admin-ui.tar.gz` of its own version from the GitHub release, checks its SHA-256 against the one fixed in the program, and keeps the pages in `ui/<version>/` under `AX_ADMIN_HOME`. Later starts need no network.

| Variable | Meaning |
|---|---|
| `AX_ADMIN_UI_DIR` | Serve the interface from this folder (an unpacked `ax-admin-ui.tar.gz`) and download nothing |
| `AX_ADMIN_UI_URL` | Download `ax-admin-ui.tar.gz` from this address instead of the GitHub release. The SHA-256 check stays |

```bash
AX_ADMIN_UI_DIR=~/ax-admin-ui ax admin --port 0 --no-open
```

### Separate `ax-admin` program (optional)

![install-admin.sh --help: the separate ax-admin program](/screenshots/cli-installer-admin-help.png)

For a computer without `ax`, the same interface exists as a separate program, `ax-admin`. It takes the same options and commands (`ax-admin`, `ax-admin connections`, `ax-admin version`), uses the same `AX_ADMIN_HOME` folder and key store, and holds its pages itself. See [Separate ax-admin program (optional)](/guides/remote-admin/#separate-ax-admin-program-optional) for where to get it.

## `ax server sync`, `apply` and `run`

![ax server sync --help](/screenshots/cli-help-server-sync.png)

In headless ax and in the full ax. A headless build made without the `replication` feature does not have the command.

An enrolled Replica contributes native and locally edited knowledge to the configured Primary and receives the combined cluster snapshot. Empty peers and omitted records cannot delete existing local data. Conflicting origins use separate IDs; prior accepted revisions remain retained. Both nodes must support protocol 3. Full graph, indexed source, logs and project-scoped conversation history travel in verified chunks alongside the knowledge exchange.

```bash
# Pair once: stores this node's own credential under ~/.ax/server/.
ax server enroll --config ./ax-replica.json
ax server sync --config ./ax-replica.json
ax server status --config ./ax-replica.json
# Also make received memories available in this node's vault.
ax server apply --config ./ax-replica.json
# Continue applying memory copies; rules/skills require review.
ax server run --config ./ax-replica.json --auto-apply-memories
```

`sync` stages received state; `apply` and `run --auto-apply-memories` project the full graph, source, logs, conversation history and memory under separate node identities. Settings pairing enables complete application automatically. Locally edited imports stay intact and are contributed as variants; received policy is not activated automatically. See [Standalone Ax](/guides/standalone-ax/#empty-primary-existing-replica-and-conflicts) for enrollment, limits and retained source history.

### `ax server enroll`

![ax server enroll --help](/screenshots/cli-help-server-enroll.png)

Full ax only. Pairs a Replica with its Primary; only a replica configuration can enroll. Each project's shared key, read from its `token_env` variable, is presented once to the Primary's enrollment route. The first answer carries a credential for this node alone, stored in a file only the current user can read under `~/.ax/server/node-credentials/`. Later projects are added with that credential, and every replication request sends only it, never the shared key. When the stored credential is lost or damaged, run `ax server enroll` again to pair anew.
