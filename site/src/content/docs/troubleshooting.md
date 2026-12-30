---
title: Troubleshooting
description: Fixes for the most common ax issues.
---

## "ax not initialized"

Run `ax init` in your project directory first.

![ax init --help](/screenshots/cli-help-init.png)

## Indexing is slow

Large committed directories (mobile apps, vendored SDKs, e2e test trees) bloat the index even when gitignored paths are skipped. Add them to `exclude` in `ax.json` at the project root — see [Configuration](/getting-started/configuration/). Use `--quiet` to reduce CLI output overhead.

![ax mcp remote init without flags writes .ax/remote-mcp.json and prints the key once and the serve command](/screenshots/cli-remote-init-defaults.png)

## Agent reports `Mode: CLI` or `Mode: DEGRADED`

`Mode: CLI` means the agent could not reach the ax MCP server and uses the `ax` CLI instead. That is a transport change, not a fault: the CLI provides every feature (graph, memory, sessions, policy), and the agent keeps working at full functionality. `Mode: DEGRADED` means an ax capability failed through the CLI too: `ax` could not be found, or a CLI command returned an error.

![ax mcp remote serve --help: the server a cloud deploy runs](/screenshots/cli-help-mcp-remote-serve.png)

```bash
ax doctor --capabilities
```

The report separates the transport (MCP), the executable and the features. `mode: full` with no MCP client configured is a normal CLI-only setup. A failed feature names its repair command.

![ax mcp remote serve in a folder without a configuration names the places it looked and suggests ax mcp remote init](/screenshots/cli-remote-serve-no-config.png)

Instruction files written by an older ax may still say that an unreachable MCP server means `Mode: DEGRADED`. ax does not overwrite rules and skills you may have edited. `ax init` refreshes the marked ax block in `AGENTS.md`, `CLAUDE.md` and similar files. For a rule or skill under `.agents/`, compare it with the current wording and edit it by hand, or remove the file and run `ax init` to write the current one.

![ax mcp remote init --help: the configuration and the first API key](/screenshots/cli-help-mcp-remote-init.png)

## MCP hits `database is locked` / agents go DEGRADED

Cursor reports **DEGRADED** when the `user-ax` MCP stdio process fails tool discovery or returns `SQLITE_BUSY` (`database is locked`, code 5). This is common when **two IDEs both spawn `ax serve --mcp` against the same project** (same `.ax/ax.db`) without the shared daemon.

![ax serve --help](/screenshots/cli-help-serve.png)

ax hardens this by default:

![A session opened from the call log](/screenshots/ax-admin-page-activity-logs-open.png)

- WAL mode + **180s** SQLite `busy_timeout` (override with `AX_DB_BUSY_TIMEOUT_SECS`)
- The shared usage database (`~/.ax/usage.db`) waits at most **10s** for a busy writer or a free connection, so a contended file fails the usage write fast instead of stalling a tool call (override with `AX_USAGE_DB_BUSY_TIMEOUT_SECS`, 1 to 600)
- Writers **wait up to 180s** for `.ax/ax.lock` instead of failing immediately
- Stale `ax.lock` / dead daemon PIDs are cleared on open and on `ax daemon restart`
- Maintenance uses `wal_checkpoint(PASSIVE)` so optimize does not starve readers
- `ax_status` is read-only: it never refreshes or imports policy, so admin polling cannot lock the database
- Policy tools refresh policy only when a policy file, a config file or a stored rule changed. An unchanged policy takes no write lock; a changed one waits for other writers (`BEGIN IMMEDIATE`) instead of failing. `ax_preflight`, `ax_rules` and `ax_skill` wait at most **750 ms** for a refresh (`AX_POLICY_REFRESH_BUDGET_MS`, 50 to 30000) and then answer from the last verified policy with `policyFreshness.state = "refreshing"`; `ax_guard` and `ax_policy_capture` always wait. Policy is re-verified at least every **60 s** (`AX_POLICY_RECONCILE_SECS`, 0 to 3600)
- A repeated warning is logged once a minute with how often it occurred; `ax_status` returns the counts and p50/p95/p99/max latency per tool in `performance` (structured content), including one series per preflight stage (`preflight.<stage>`) and the time a call queued behind another call on the same server (`tool.<name>.engine_wait`). Each `ax_preflight` reply carries `timings` with the milliseconds of every stage, and a preflight slower than one second logs its three slowest stages

Healthy path: each IDE attaches as a thin **stdio proxy** to one **shared per-project daemon**. If the daemon fails to start within ~10s when the IDE first connects, ax falls back to an **embedded** MCP engine inside each client — multiple writers → locks → DEGRADED. Once attached, a proxy reconnects by itself when the daemon restarts.

![ax mcp remote proxy --help: the bridge for an IDE that speaks only stdio](/screenshots/cli-help-mcp-remote-proxy.png)

Mitigations:

![AX_VERIFY=require refuses an install it cannot check](/screenshots/cli-installer-verify.png)

1. **Reload the shared daemon** (preferred):

```bash
ax daemon restart
```

2. Proxies reconnect on their own within 15 seconds. If the IDE still shows DEGRADED after that, run **MCP: Restart Servers** (or reload the window).
3. **Stale lock after a crash** — `ax unlock` clears the lock. When a live process still holds it, only that process is stopped, and only if it is an ax process (SIGTERM first, SIGKILL after 5 seconds). Other ax processes keep running.
4. Avoid starting a second long `ax index` / `ax init` while one is already running (the second will wait, then proceed).
5. **Network filesystem** — WAL may not work reliably on SMB/NFS or WSL2 `/mnt`. Keep the project (with `.ax/`) on a local disk.
6. Prefer **one primary IDE MCP client** for a workspace when the daemon keeps failing; search today's `<project>/.ax/mcp-verbose-YYYY-MM-DD.log` for `attached to ax daemon`.

## MCP server not connecting

Your agent starts the server itself (proxy → shared daemon). Verify the project is indexed (`ax status`), check `ax daemon status`, run `ax daemon restart`, and re-run `ax install` to rewrite MCP config if needed.

![ax daemon status](/screenshots/cli-run-daemon-status.png)

## MCP Logging empty / Quality score stuck

1. Logging is always enabled. Confirm the MCP project path and reconnect MCP.
2. Confirm today's `<project>/.ax/mcp-verbose-YYYY-MM-DD.log` grows after an agent turn.
3. Read the log file directly, and check that it is the file of the project the agent is connected to: the log is per project. For a remote Ax, the **Logging** page of [ax-admin](/guides/remote-admin/) lists the MCP calls that environment handled (it needs the admin grant).
4. Install `ax savings hook install` so sessions tag `session=` for tighter `ax mcp audit` correlation.

Full playbook: [MCP Logging & Quality](/guides/mcp-quality/#troubleshooting).

![ax mcp remote login --help: the same sign-in from a terminal](/screenshots/cli-help-mcp-remote-login.png)

## Logging shows only Internal (0 inbound / 0 outbound) when using the CLI

Domain rows such as **Internal · CLI** or **Internal · Policy** are expected for lifecycle detail. **Inbound** and **Outbound** appear when the CLI emits `ToolTrace` lines (`inbound tool=ax_…` / `outbound tool=ax_…`), which shipped in **ax 8.4.4**.

![A tool call in ax logs](/screenshots/cli-logs-tool.png)

1. Check `ax --version` — upgrade if below 8.4.4. Headless ax: run `install-slim.sh` again. Full ax: `ax upgrade`, or re-run `install.ps1` / `install.sh`.
2. In the project that Logging is watching, run for example `ax explore "auth"` or `ax policy match "deploy"`.
3. Look at the log again — today's `<project>/.ax/mcp-verbose-YYYY-MM-DD.log` should now hold `inbound tool=` and `outbound tool=` lines for that command.

See [Directions: Inbound, Outbound, Internal](/guides/mcp-quality/#directions-inbound-outbound-internal).

![install-slim.sh --version: one specific build](/screenshots/cli-installer-pinned.png)

## ax-admin Usage shows no model use, or 0 tokens saved

**No model use recorded this month.** Tokens and cost come from the transcripts of Claude Code and Cursor on the machine that runs Ax. Open **Usage** in ax-admin: under **Tokens and cost**, "Where this comes from" lists each folder with what was found. "folder not found" means that agent is not installed for the user the server runs as, or keeps its files elsewhere (set `CLAUDE_CONFIG_DIR` for Claude Code). An agent that is not in the list, such as GitHub Copilot, is not read. Press **Import now** after a change. From a shell the same read is:

![ax model list --help](/screenshots/cli-help-model-list.png)

```bash
ax tool ax_cost --args '{"import": true}'
```

**0 tokens saved.** Savings are counted when the agent asks the graph (`ax_explore`, `ax_node`, `ax_search`, `ax_context`, or `ax explore`, `ax node`, `ax query` on the command line) instead of reading files. The **Savings detail** card names the calls it saw this month. When they are all `ax_preflight`, the agent gets its rules from Ax but still reads files itself: check that the rules of `ax install` are in the project and that the agent can run `ax` or reach the MCP server.

![ax install --help](/screenshots/cli-help-install.png)

## Grep or Read was denied

The read-guard hook blocks the first whole-file Read of an indexed source file, and the first Grep whose pattern names a symbol the graph already has. A pattern that joins several names with `|` is the same kind of search: each name is checked, and a hit is denied once. The message lists the graph hits and the ax call to use (`ax_search`, `ax_node`, `ax_callers`, `ax_callees`, `ax_impact`).

![A bridge.message event in the offline spool, imported once](/screenshots/cli-bridge-offline.png)

A phrase, a CSS class, a regex, the name of a C# or C++ namespace, or a name that is not in the graph is not blocked. Repeating the same search is allowed, so an edit that needs the raw text can proceed. Set `AX_READ_GUARD=off` to disable the hook.

![ax model off --help](/screenshots/cli-help-model-off.png)

## Missing symbols

The MCP server auto-syncs on save (wait a couple of seconds). Run `ax sync` manually if needed. Check that the file's language is [supported](/reference/languages/) and isn't excluded via `.gitignore`, built-in skip dirs (`node_modules`, `target`, …), or `ax.json` `exclude`.

![ax sync --help](/screenshots/cli-help-sync.png)

## `ax upgrade` does not upgrade

Headless ax has no `ax upgrade`: the command exits with a message. Upgrade by running the installer again:

![ax upgrade --help](/screenshots/cli-help-upgrade.png)

```bash
# Linux, macOS, WSL2
curl -fsSL https://getax.wenneker.io/install-slim.sh | sh
```

```powershell
# Windows
irm https://getax.wenneker.io/install-slim.ps1 | iex
```

An `ax` that does have `ax upgrade` is an older full ax. The full ax is no longer released; `ax upgrade` there installs headless ax. See [Existing installations](#existing-installations).

![install-slim.sh installing headless ax](/screenshots/cli-installer-run.png)

## Install: "Cannot find the newest release" or a 403 from the GitHub API

The installers ask the GitHub API which release is newest. A company proxy can block that API, and a shared office connection can use up GitHub's limit per address, which answers `403 Forbidden`. The installers then read the newest version from `https://getax.wenneker.io/releases/latest.txt`, and after that from GitHub's latest-release page, and install it. The download itself comes from `github.com`, not from the API.

![The install commands on getax.wenneker.io](/screenshots/home-install-desktop.png)

When neither can be read either, name the release yourself:

![install-admin.sh --help: the separate ax-admin program](/screenshots/cli-installer-admin-help.png)

```powershell
$env:AX_VERSION = 'v2026.1.0'; irm https://getax.wenneker.io/install-slim.ps1 | iex
```

```bash
curl -fsSL https://getax.wenneker.io/install-slim.sh | sh -s -- --version v2026.1.0
```

The newest version is listed on [GitHub Releases](https://github.com/GaryWenneker/ax/releases/latest).

![Settings > Status: the version of ax and the interface](/screenshots/ax-admin-page-system-settings-section-status.png)

## Windows: the install command is not allowed, or stops in constrained language mode

On a managed computer, policy can refuse `irm … | iex`, refuse unsigned script files, or run PowerShell in constrained language mode, where the installer stops with "Method invocation is supported only on core types in this language mode". Nothing is installed in that case. Check the session:

![The PowerShell installer](/screenshots/install-slim-ps1-rollback.png)

```powershell
$ExecutionContext.SessionState.LanguageMode
Get-ExecutionPolicy -List
```

[A managed Windows computer](/guides/headless-ax/#a-managed-windows-computer) shows how to run the downloaded script file, and how to install `ax` by hand with built-in cmdlets, checked against `SHA256SUMS`. The visual interface needs no install of its own: run [`ax admin`](/guides/remote-admin/#ax-admin-in-headless-ax).

![ax admin --help](/screenshots/cli-help-admin.png)

## Windows: "Access is denied" during install

`install-slim.ps1` runs the downloaded program once (`version`) before it replaces the installed one. It does that inside its install folder (`%LOCALAPPDATA%\ax-slim`), not in `%TEMP%`, because device policy on managed computers (AppLocker, App Control for Business, attack surface reduction rules or the antivirus) often blocks programs in the temp folder.

![The installed ax](/screenshots/cli-installer-version.png)

When Windows still answers "Access is denied", that policy also covers the install folder. Ask your IT department to allow the program, or install it to a folder where programs may run:

![ax install --mode cli-only](/screenshots/cli-install-cli-only.png)

```powershell
$env:AX_SLIM_INSTALL_DIR = 'C:\Tools\ax'; irm https://getax.wenneker.io/install-slim.ps1 | iex
```

The installed program is left as it was when the check fails. For the separate `ax-admin` program, see [Separate ax-admin program (optional)](/guides/remote-admin/#separate-ax-admin-program-optional).

![ax model check](/screenshots/cli-run-model-check.png)

### "Access is denied" after an upgrade that worked

`ax` ran during the install and Windows refuses it seconds or minutes later: `Program 'ax.exe' failed to run: Access is denied`. A device policy with a reputation check (Smart App Control, Microsoft Defender or another antivirus) lets a new program start and decides afterwards. The installer's own trial start cannot see that.

![ax db check](/screenshots/cli-run-db-check.png)

Wait a few minutes and start `ax` again first. A security scan can hold a new program for a short time after its first start and then let it run.

![ax doctor --help: checks after any way of installing](/screenshots/cli-help-doctor.png)

`install-slim.ps1` keeps the ax it replaced as `bin\ax.exe.previous`. Put it back; this downloads nothing:

![install-slim.sh --uninstall](/screenshots/cli-installer-uninstall.png)

```powershell
$env:AX_ROLLBACK = '1'; irm https://getax.wenneker.io/install-slim.ps1 | iex
```

The same command swaps the two programs again, for when the new ax is allowed. If it answers that there is no previous ax, that install was made by an installer from before this, or it was a first install: install the release that worked by name, for example `$env:AX_VERSION = 'v2026.5.0'; irm https://getax.wenneker.io/install-slim.ps1 | iex`. See [Back to the previous ax](/guides/headless-ax/#back-to-the-previous-ax).

![ax version in a new terminal](/screenshots/cli-version.png)

When `ax.exe` runs and the separate `ax-admin.exe` is refused, policy allows programs one by one and `ax-admin.exe` is not on its list. Start the interface from ax instead; it needs no second program:

![ax admin version: the version of the interface](/screenshots/cli-admin-version.png)

```powershell
ax admin
```

See [`ax admin` in headless ax](/guides/remote-admin/#ax-admin-in-headless-ax).

![ax admin connections: the saved connections that ax admin and ax-admin share](/screenshots/cli-help-admin-connections.png)

### `ax admin` cannot download the interface

`ax admin` downloads its pages once, on the first start, from the GitHub release of its own version. When that fails it names the address it tried. Behind a proxy, set `HTTPS_PROXY`; `github.com` and `release-assets.githubusercontent.com` must be reachable. ax trusts its built-in list of certificate authorities and not the certificate store of the computer, so a proxy that inspects HTTPS with a company certificate makes the download fail with a certificate error, also when `HTTPS_PROXY` is set. Without access, or behind such a proxy, download `ax-admin-ui.tar.gz` on another computer, unpack it and point `AX_ADMIN_UI_DIR` at the folder:

![A model to download](/screenshots/ax-admin-detail-local-models.png)

```powershell
$env:AX_ADMIN_UI_DIR = "$env:LOCALAPPDATA\ax-admin-ui"
ax admin
```

"is not the one this ax was built for" means the downloaded file has another SHA-256 than the one fixed in your `ax`: a proxy changed it, or the address serves the archive of another version. ax unpacks nothing then. See [Without a download](/guides/remote-admin/#without-a-download).

![ax bridge push without an ax remote server](/screenshots/cli-bridge-no-remote.png)

The full ax's own `ax upgrade` on Windows can stop with "park current install: Access is denied" while an agent or `ax web` still runs it from `%LOCALAPPDATA%\ax\current`. Run `install-slim.ps1` instead: it stops those programs, removes that folder and installs headless ax.

![ax web --help](/screenshots/cli-help-web.png)

## Windows: `ax` is installed but not found

`install-slim.ps1` adds `%LOCALAPPDATA%\ax-slim\bin` (or `%AX_SLIM_INSTALL_DIR%\bin`) to your user `PATH` and to the current PowerShell session, then checks `Get-Command ax`. It needs no administrator rights and keeps the other entries, including `%VARIABLE%` entries, as written.

![ax install --target cursor](/screenshots/cli-install-target.png)

An earlier version of the installer could merge the ax folder into the existing entry when the user `PATH` had exactly one entry (a new Windows account has one: `%USERPROFILE%\AppData\Local\Microsoft\WindowsApps`). Both entries then stopped working. Run the installer again; to check the result:

![ax model status](/screenshots/cli-run-model-status.png)

```powershell
(Get-Item 'HKCU:\Environment').GetValue('Path', '', 'DoNotExpandEnvironmentNames') -split ';'
Get-Command ax
```

Repair a merged entry by hand in **Edit environment variables for your account**: split it into `%USERPROFILE%\AppData\Local\Microsoft\WindowsApps` and the ax folder.

![Settings > Local models](/screenshots/ax-admin-page-system-settings-section-local-models.png)

When a device or group policy blocks the change, the installer says so, prints the full path of `ax.exe` and the command to add the folder yourself. ax works by its full path in the meantime. Agents can use it too:

![install-slim.sh --help](/screenshots/cli-installer-help.png)

```powershell
$env:AX_BIN = "$env:LOCALAPPDATA\ax-slim\bin\ax.exe"; ax init --all
```

A terminal that was open during the install does not see a `PATH` change; open a new one.

![ax status in a terminal](/screenshots/cli-status.png)

## Wrong or old version

```bash
ax version
```

Compare the output with [latest.txt](https://getax.wenneker.io/releases/latest.txt) and run the installer again to upgrade. `--version vX.Y.Z` (or `AX_VERSION`) installs a specific release:

![ax server status](/screenshots/cli-run-server-status.png)

```bash
curl -fsSL https://getax.wenneker.io/install-slim.sh | sh -s -- --version v2026.1.0
```

See [Headless ax](/guides/headless-ax/#install) for every installer option. When the version stays the same after installing, another `ax` comes first on `PATH`; see below.

![ax install --yes --all](/screenshots/cli-install-all.png)

## Existing installations

`ax version` of headless ax ends in `(headless)`. An `ax` without that ending is the full ax, which is no longer released. Running an installer, or `ax upgrade` in the full ax, replaces it with headless ax; see below.

![ax version --help](/screenshots/cli-help-version.png)

### Which binary is active

ax can exist in more than one place. **The first match on `PATH` wins** in the current shell.

![An answer from the answer model](/screenshots/ax-admin-detail-history-model-answer.png)

```bash
# macOS / Linux / WSL2
which -a ax
ax version
```

```powershell
# Windows
Get-Command ax -All | Format-Table Source
ax version
```

Headless ax is one program: `/usr/local/bin/ax` or `~/.local/bin/ax` on Linux, WSL2 and macOS, and `%LOCALAPPDATA%\ax-slim\bin\ax.exe` on Windows. Other paths in the list are an older full ax (for example under `%LOCALAPPDATA%\ax\current`, in `~/.cargo/bin`, or from Homebrew).

![ax offline list](/screenshots/cli-run-offline-list.png)

### Move from the full ax to headless ax

1. Run the headless installer (or the old `install.sh` / `install.ps1` command, which runs it):

```bash
curl -fsSL https://getax.wenneker.io/install-slim.sh | sh
```

```powershell
irm https://getax.wenneker.io/install-slim.ps1 | iex
```

   It replaces the full ax in the bin directory and in `~/.cargo/bin`, stops `ax web` and `ax desktop`, removes the full ax's program folders (`~/.ax/current`, `~/.ax/versions` and upgrade leftovers; on Windows the same folders under `%LOCALAPPDATA%\ax` and their `PATH` entries) and runs `ax init --all`, so agent hooks and MCP configurations start headless ax. Set `AX_SKIP_PROJECT_INIT=1` to skip that last step and run `ax init --all` yourself.
2. Open a new terminal. `ax version` ends in `(headless)`.
3. If `which -a ax` or `Get-Command ax -All` still lists a full ax, for example from Homebrew (`brew uninstall ax`), remove it or put the headless directory first on `PATH`.

   ![ax desktop --help](/screenshots/cli-help-desktop.png)

In the full ax, `ax upgrade` also installs headless ax in place of the running binary. The program folders of the full ax stay until you run the installer once.

![ax turn status](/screenshots/cli-run-turn-status.png)

Project data in each project's `.ax/` directory and user data in `~/.ax/` stay as they are. For the visual interface, run [`ax admin`](/guides/remote-admin/#ax-admin-in-headless-ax); see [Headless ax and ax-admin](/guides/phase-out/) for what replaces each Command Center page.

![The Call log](/screenshots/ax-admin-page-activity-logs.png)

### Still stuck?

1. Check [latest.txt](https://getax.wenneker.io/releases/latest.txt) and [GitHub Releases](https://github.com/GaryWenneker/ax/releases/latest).
2. Install a specific release with `--version` (see above).
3. Report `ax version` and the output of `which -a ax` (Unix) or `Get-Command ax -All` (Windows) when opening an issue.

## Reinstall the CLI

```bash
# Linux, macOS, WSL2: headless ax
curl -fsSL https://getax.wenneker.io/install-slim.sh | sh
```

```powershell
# Windows: headless ax
irm https://getax.wenneker.io/install-slim.ps1 | iex
```

The visual interface comes with ax: run `ax admin`. For the separate `ax-admin` program, see [Separate ax-admin program (optional)](/guides/remote-admin/#separate-ax-admin-program-optional).

![The answer model page](/screenshots/ax-admin-detail-answer-model.png)

## Sharing one checkout between Windows and WSL

Don't point both at the same `.ax/` lock and database — SQLite locking across the WSL2/Windows boundary is unreliable. Use separate index dirs per OS if needed.

![ax policy index --help](/screenshots/cli-help-policy-index.png)


## My rules/skills were overwritten after reinstall

Install, init, and `ax policy sync --fix` keep a deleted rule or skill deleted. A file that is still on disk is not rewritten. `ax policy restore-item <id>` or `ax policy sync --fix --force` puts one item back. `ax policy history` shows the record.

![ax policy sync --help](/screenshots/cli-help-policy-sync.png)

If an older build rewrote your files, restore them from backup or git, then upgrade. Do **not** pass `--force` unless you want templates to replace local edits on purpose.

![Local MCP controls with consistent spacing and dropdown chevron](/screenshots/cc-settings-remote-dark.png)
