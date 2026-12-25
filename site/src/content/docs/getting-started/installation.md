---
title: Installation
description: Install headless ax on Linux, macOS, Windows and WSL2, then run ax install and ax init in your project. Run ax admin for the visual interface.
---

You install one program, `ax`. It is headless: the CLI and the MCP server. The visual interface comes with it: run `ax admin`. The installer downloads a published binary for your operating system and CPU. You do not clone the repository or build ax for this.

![The installed ax: one program, headless](/screenshots/cli-installer-version.png)

ax is a **native Rust binary**. No Node.js and no Rust toolchain are required.

![ax doctor --capabilities: what the one binary can do](/screenshots/cli-doctor-capabilities.png)

<small>Every release archive carries a GitHub artifact attestation. See [Check where an archive was built](#check-where-an-archive-was-built).</small>

| You have | Install | Section |
|---|---|---|
| Linux, macOS, Windows, WSL2, a container, a sandbox or CI | headless `ax` with `install-slim.sh` / `install-slim.ps1` | [1](#1-install-ax-headless-on-linux) |
| The visual interface | `ax admin`, after step 1; nothing else to install | [2](#2-the-visual-interface-ax-admin) |

<a id="1-install-with-the-shell"></a>
<a id="linux-sandboxes-and-containers-headless"></a>
<a id="1-install-ax-headless-on-linux"></a>

## 1. Install ax headless on Linux, macOS, Windows and WSL2

Headless ax is `ax`: CLI and MCP server, without a built-in interface, desktop client or self-update. It is released for Linux, macOS and Windows, on x64 and arm64: Linux from v10.1.1, macOS and Windows from v10.1.3. In WSL2 it is the Linux binary. Use it on a workstation, a server, a Vercel Sandbox, an Azure Container Apps job, a CI runner or another machine without a screen.

![install-slim.sh installing the newest release](/screenshots/cli-installer-run.png)

```bash
curl -fsSL https://getax.wenneker.io/install-slim.sh | sh
```

The same command works in a Linux shell, in a WSL2 distribution and in the macOS Terminal. On Windows itself, run this in PowerShell:

![The install commands on getax.wenneker.io](/screenshots/home-install-desktop.png)

```powershell
irm https://getax.wenneker.io/install-slim.ps1 | iex
```

The installer picks the binary for the system and CPU and puts it in `/usr/local/bin` as root, otherwise in `~/.local/bin`; on Windows in `%LOCALAPPDATA%\ax-slim\bin`, which it adds to your user `PATH`. It does not configure agents and does not create an `~/.ax` install tree. Headless ax never updates itself: run the installer again to upgrade. On a machine that still runs the full ax, it replaces the full ax (see below), and it tells you when another `ax` comes first on `PATH`. Options such as `--version`, `--bin-dir` and `--uninstall` are in [Headless ax](/guides/headless-ax/#install).

![install-slim.sh --help: --version, --bin-dir and --uninstall](/screenshots/cli-installer-help.png)

With [Chocolatey](https://community.chocolatey.org/packages/ax-agent) on Windows, the package is `ax-agent`:

![The PowerShell installer on Windows](/screenshots/install-slim-ps1-rollback.png)

```powershell
choco install ax-agent -y
choco upgrade ax-agent -y
```

Chocolatey installs `ax.exe` in its own package folder and puts an `ax` shim on `PATH`; `choco uninstall ax-agent` removes both. Each release is packaged automatically and is listed on Chocolatey once its moderators have approved that version. Use one way to install per machine: Chocolatey or `install-slim.ps1`.

On macOS, Linux or WSL2, install AX with [Homebrew](https://brew.sh) from the [garywenneker/ax tap](https://github.com/GaryWenneker/homebrew-ax). In WSL2, run the command in the Linux distribution where you installed Homebrew.

![ax doctor --help: checks after any way of installing](/screenshots/cli-help-doctor.png)

![The install commands on a phone](/screenshots/home-install-mobile.png)

```bash
brew install garywenneker/ax/ax
brew upgrade garywenneker/ax/ax
```

The formula installs the same release archive as `install-slim.sh`, checked against its checksum, in Homebrew's own prefix (`/opt/homebrew/bin` on Apple silicon, `/usr/local/bin` on Intel Macs, `/home/linuxbrew/.linuxbrew/bin` on Linux); `brew uninstall ax` removes it. Each release updates the tap automatically. Use one way to install per machine: Homebrew or `install-slim.sh`. An `ax` the installer put in `~/.local/bin` comes first on `PATH` when that folder is listed first; `which -a ax` shows every `ax` on `PATH`.

- **Windows**: `install-slim.ps1` in PowerShell installs the Windows program. See [Windows](/guides/headless-ax/#windows).
- **Windows with device policy** (a company laptop with application control, a proxy or a restricted PowerShell): the installers need no administrator rights. See [A managed Windows computer](/guides/headless-ax/#a-managed-windows-computer) for what they need, what policy can block, and how to install by hand.
- **WSL2**: use the shell installer or Homebrew in your WSL2 Linux terminal. See [WSL2](/guides/headless-ax/#wsl2-on-windows).
- **macOS**: `~/.local/bin` is not on `PATH` by default. See [macOS](/guides/headless-ax/#macos).

### Versions

Ax is numbered by year, with a build number inside the year: `2026.1.0`, `2026.2.0`, `2026.3.0`, and `2027.1.0` for the first build of the next year. New builds come out between larger changes, and each build raises the build number by one. A fix on top of a build raises the last part (`2026.3.1`). Headless ax and `ax-admin` carry the same number. `ax version` prints it, for example `ax 2026.1.0 (headless)`. To install a specific build, pass `--version v2026.1.0`.

![Settings > Status: the version of ax and the interface](/screenshots/ax-admin-page-system-settings-section-status.png)

![install-slim.sh --version: one specific build](/screenshots/cli-installer-pinned.png)

### Containers and the cloud

To run it in the cloud without installing anything locally, deploy it as a hosted remote MCP server for one repository:

![ax mcp remote --help: the hosted remote MCP server](/screenshots/cli-help-mcp-remote.png)

<div class="ax-deploy-row">
<a class="ax-deploy" data-provider="azure" href="https://portal.azure.com/#create/Microsoft.Template/uri/https%3A%2F%2Fgetax.wenneker.io%2Fdeploy%2Fazure%2Fcontainer-apps%2Fazuredeploy.json" target="_blank" rel="noopener noreferrer">Deploy to Azure</a>
<a class="ax-deploy" data-provider="render" href="https://render.com/deploy?repo=https://github.com/GaryWenneker/ax" target="_blank" rel="noopener noreferrer">Deploy to Render</a>
<a class="ax-deploy" data-provider="koyeb" href="https://app.koyeb.com/deploy?type=docker&amp;name=ax-mcp&amp;image=ghcr.io%2Fgarywenneker%2Fax-slim%3A2026.13.14-server&amp;ports=8080%3Bhttp%3B%2F&amp;env%5BPORT%5D=8080&amp;env%5BAX_REPO_URL%5D=https%3A%2F%2Fgithub.com%2FOWNER%2FREPO&amp;env%5BAX_API_KEY%5D=CHANGE_ME&amp;env%5BAX_PROJECT_ID%5D=project" target="_blank" rel="noopener noreferrer">Deploy to Koyeb</a>
</div>

See [Deploy to the cloud](/guides/headless-ax/#deploy-to-the-cloud) for what each button creates and the API key it needs, and [Headless ax](/guides/headless-ax/) for options, container images, an Azure job that indexes once, and Vercel Sandbox.

![ax mcp remote serve --help: the server a cloud deploy runs](/screenshots/cli-help-mcp-remote-serve.png)

<a id="ax-admin-separate-application"></a>

<a id="2-install-ax-admin-on-windows-macos-and-linux"></a>

## 2. The visual interface: ax admin

The visual interface comes with headless ax. Start it with:

![The interface served by ax admin](/screenshots/ax-admin-in-ax.png)

```bash
ax admin
```

The first start downloads the pages of the interface (about 0.8 MB) from the release of your ax version and checks them. Later starts need no network. The interface opens in your browser on `http://127.0.0.1:7080/`.

![ax admin --help](/screenshots/cli-help-admin.png)

It manages an Ax through its remote MCP address, so that Ax must run `ax mcp remote serve`. See [ax-admin](/guides/remote-admin/) for the connect screen and the pages, [`ax admin` in headless ax](/guides/remote-admin/#ax-admin-in-headless-ax) for the options and a computer without internet, and [Remote MCP](/guides/remote-mcp/) for the server side. On a computer without `ax`, see [Separate ax-admin program (optional)](/guides/remote-admin/#separate-ax-admin-program-optional).

![The connect screen: the remote MCP address of an Ax](/screenshots/ax-admin-connect.png)

<a id="3-macos-and-windows-ax-today"></a>
<a id="3-the-full-ax"></a>
<a id="linux"></a>

:::note[The full ax is replaced by headless ax]
The full ax, with the built-in Command Center, is not released any more. On a machine that still runs it, any of these moves it to headless ax:

- the headless installer above (`install-slim.sh`, `install-slim.ps1`);
- the old install command (`install.sh`, `install.ps1`), which now runs the headless installer;
- `ax upgrade` in the full ax, which downloads headless ax.

The installers replace the full ax, stop its programs, remove its program folders (`~/.ax/current` and `~/.ax/versions`, or `%LOCALAPPDATA%\ax\current` on Windows) and run `ax init --all`, so agent hooks and MCP configurations start headless ax. Projects, memories and settings stay. Headless ax uses the same database schema and brings an older database up to date when it opens it. See [Headless ax and ax-admin](/guides/phase-out/).
:::

![ax upgrade --help](/screenshots/cli-help-upgrade.png)

<a id="2-run-ax-install"></a>

## 3. Run ax install

Connect ax to the editor or agent you already use:

![ax install --help](/screenshots/cli-help-install.png)

```bash
ax install
```

This is the step that wires ax in. `install-slim.sh` and `install-slim.ps1` only install the binary, so you run `ax install` yourself. The command:

![ax install --yes](/screenshots/cli-install-yes.png)

- Detects **Claude Code**, **Cursor**, **Codex CLI**, **opencode**, **Hermes Agent**, **Gemini CLI**, **Antigravity IDE**, and **Kiro**.
- Writes each agent's MCP config (`ax serve --mcp`).
- Adds a marker-fenced ax section to agent instruction files where applicable (`CLAUDE.md` / `AGENTS.md` / `GEMINI.md`). Removed cleanly by `ax uninstall`.
- Creates `~/.ax/config.json` with an empty scaffold for [global index defaults](/getting-started/configuration/#global-config-axconfigjson) if the file doesn't exist yet.

`ax install` connects your agent. It does not set up a project. After `ax install`, run `ax init` in each directory where you want to use ax.

![ax init in a project, the step after ax install](/screenshots/cli-init.png)

Restart your agent after this so it loads the MCP config.

![~/.ax/config.json, created by ax install](/screenshots/cli-config-scaffold.png)

### CLI-only (no MCP)

If your agent must not load MCP — or you want instruction files without server configs:

![ax install --mode cli-only](/screenshots/cli-install-cli-only.png)

```bash
ax install --mode cli-only
```

That seeds Cursor, VS Code/Copilot, Windsurf, Continue, Claude, Gemini, Cline/Antigravity, and shared `AGENTS.md` rules/skills. It does **not** write MCP JSON, plugins, daemons, or IDE hooks. See [CLI-only mode](/guides/cli-only/).

![The skills it seeds, listed by ax policy skills](/screenshots/cli-policy-skills.png)

<a id="from-the-command-center"></a>

### One agent at a time

To connect one IDE or agent, name it with `--target`:

![ax install --target cursor](/screenshots/cli-install-target.png)

```bash
ax install --target cursor
ax install --target vscode
```

Ids are case-insensitive and the flag can be repeated. `ax install --all` configures every supported agent, not only the detected ones. `ax uninstall` removes the ax entries from the agent MCP configuration files again. After each run the command reports what it wrote; reload the IDE window or restart the agent so it picks up the change. See [`ax install`](/reference/cli/#ax--ax-install) for every flag and [Integrations](/reference/integrations/) for the file each agent uses.

![ax install --yes --all](/screenshots/cli-install-all.png)

### From the agent's own plugin command

Claude Code, Codex and Gemini CLI can add ax with their own plugin command. The package holds no program, no MCP server entry and no hook: it carries one setup step, which installs the release with the installer of step 1 and then runs `ax install` for that agent.

![The three packages: a manifest and a setup text each](/screenshots/cli-plugin-files.png)

```bash
# Claude Code
claude plugin marketplace add GaryWenneker/ax --sparse .claude-plugin packaging/claude-code-plugin
claude plugin install ax@getax

# Codex
codex plugin marketplace add GaryWenneker/ax --sparse .agents/plugins --sparse packaging/codex-plugin
codex plugin add ax@getax

# Gemini CLI
gemini extensions install https://github.com/GaryWenneker/ax
```

| Agent | After adding it |
|---|---|
| Claude Code | run `/ax:setup` |
| Codex | start a session and ask Codex to set up ax |
| Gemini CLI | run `/ax:setup` |

`--sparse` keeps the download to the folders of the package and the files in the root of the repository, a few megabytes; without it the agent clones the whole ax repository, hundreds of megabytes. Gemini CLI downloads the source of the latest release. The setup step says what it is about to do and asks before it changes the machine. What it runs for Claude Code is the command you can also type yourself; restart the agent when it has finished.

![What the setup step of the Claude Code plugin runs](/screenshots/cli-install-target-claude.png)

### Non-interactive (scripting / CI)

```bash
ax install --yes                              # detected agents, no prompts
ax install --yes --all                        # every supported agent
ax install --yes --target cursor --target claude   # specific agents
ax install --yes --path ~/code/my-app         # workspace MCP files for that project
```

| Flag | What it does | Default |
|---|---|---|
| `--yes` | Skip prompts, install detected agents | prompt every step |
| `--all` | Install every supported agent, not only detected ones | detected only |
| `--target <id>` | Wire one agent (repeatable), e.g. `cursor`, `vscode` | — |
| `--path <dir>` | Project root for workspace MCP files | current directory |

<a id="3-run-ax-init"></a>

## 4. Run ax init

After `ax install`, run `ax init` in each directory where you want to use ax:

![ax init --help](/screenshots/cli-help-init.png)

```bash
cd your-project
ax init
```

Do this again in every other directory where you want ax. You do not run `ax init --all`.

![ax status in the next project](/screenshots/cli-status.png)

`ax init` creates `.ax/` (SQLite index + lock file) and runs a full index in one step. It also creates `.agents/rules/` and `.agents/skills/` with the default rules and skills of the [policy engine](/guides/policy-engine/). It asks which stacks and which IDEs to set up. Both choices are saved in `ax.json` and pre-checked on the next run. Unchecking an IDE you chose before removes ax from it. See [`ax init`](/reference/cli/#ax-init-path) for details.

![What ax init created: .ax and the agents folder](/screenshots/cli-init-files.png)

![ax.json after ax init: the stacks and IDEs chosen](/screenshots/cli-init-axjson.png)

## Supported platforms

Every release ships six headless ax binaries: Linux, macOS and Windows, each on x64 and arm64. Headless ax is also published as container images. `ax admin` brings the visual interface on each of them.

![ax version: the headless build](/screenshots/cli-version.png)

| Program and platform | Architectures | Install |
|---|---|---|
| ax, headless: Linux (workstations, servers, sandboxes, containers) | x64, arm64 | `install-slim.sh` or `ghcr.io/garywenneker/ax-slim` images ([guide](/guides/headless-ax/)) |
| ax, headless: WSL2 on Windows | x64, arm64 | `install-slim.sh` inside the WSL2 distribution; it installs the Linux binary ([guide](/guides/headless-ax/#wsl2-on-windows)) |
| ax, headless: macOS | x64 (Intel), arm64 (Apple Silicon) | `install-slim.sh` ([guide](/guides/headless-ax/#macos)) |
| ax, headless: Windows | x64, arm64 | `install-slim.ps1` ([guide](/guides/headless-ax/#windows)) |

The headless ax binaries for Linux are static and run on any distribution.

![ax mcp remote status on a machine without a screen](/screenshots/cli-remote-status.png)

WSL2 notes:

- Run `install-slim.sh` from a WSL shell (Ubuntu, etc.), not from PowerShell on the Windows host.
- Keep the project and `.ax/` index on the **Linux filesystem** (`~/…`), not under `/mnt/c/…`, for reliable SQLite locking.
- Windows and WSL should use **separate** `.ax/` directories if you work on the same checkout from both sides.

### Signatures

Every archive on every platform carries a GitHub artifact attestation and a Sigstore signature; the Windows programs carry no Authenticode signature. The installers check the signature themselves when [cosign](https://docs.sigstore.dev/cosign/system_config/installation/) is installed or the GitHub CLI is signed in; set `AX_VERIFY=require` to refuse an install they cannot check:

![ax mcp remote key --help](/screenshots/cli-help-mcp-remote-key.png)

![AX_VERIFY=require refuses an install it cannot check](/screenshots/cli-installer-verify.png)

```bash
curl -fsSL https://getax.wenneker.io/install-slim.sh | AX_VERIFY=require sh
```

See [Signatures and privacy](/reference/code-signing/#what-the-installers-check) for the details and the privacy policy.

### Download an archive by hand

The installers download from [GitHub Releases](https://github.com/GaryWenneker/ax/releases/latest) and check the archive against the release's `SHA256SUMS`. To fetch an archive yourself, take the one for your program, system and CPU:

![An archive downloaded, checked against SHA256SUMS and run](/screenshots/cli-download-by-hand.png)

| Program | Archives |
|---|---|
| ax, headless | `ax-slim-linux-x64.tar.gz`, `ax-slim-linux-arm64.tar.gz`, `ax-slim-darwin-x64.tar.gz`, `ax-slim-darwin-arm64.tar.gz`, `ax-slim-win32-x64.zip`, `ax-slim-win32-arm64.zip` |
| The pages of the interface for [`ax admin`](/guides/remote-admin/#ax-admin-in-headless-ax), the same for every platform | `ax-admin-ui.tar.gz` |

```bash
curl -fsSLO https://github.com/GaryWenneker/ax/releases/latest/download/ax-slim-linux-x64.tar.gz
curl -fsSLO https://github.com/GaryWenneker/ax/releases/latest/download/SHA256SUMS
grep ' ax-slim-linux-x64.tar.gz$' SHA256SUMS | sha256sum -c -
tar -xzf ax-slim-linux-x64.tar.gz
./ax-slim-linux-x64/ax version
```

Each `ax-slim-…` archive holds one folder with one program, `ax` (or `ax.exe`). Put it in a directory on your `PATH`. The release also has archives of the [separate ax-admin program](/guides/remote-admin/#separate-ax-admin-program-optional), for a computer without `ax`.

![install-admin.sh --help: the separate ax-admin program](/screenshots/cli-installer-admin-help.png)

#### Check where an archive was built

Every release archive carries a GitHub artifact attestation: signed build provenance that ties it to the Release workflow run and the `main` commit it was built from. With the [GitHub CLI](https://cli.github.com/):

```bash
gh attestation verify ax-slim-linux-x64.tar.gz --repo GaryWenneker/ax
```

The command fails for an archive that was not built by that workflow, or that was changed afterwards. Every archive also has a Sigstore signature (`<archive>.sigstore.json`) that `cosign` checks; see [Signatures and privacy](/reference/code-signing/).

![The tools of the checked ax](/screenshots/cli-tool-list.png)

![ax uninstall --help](/screenshots/cli-help-uninstall.png)

## Uninstall

```bash
ax uninstall          # remove MCP config from agents
ax uninit [path]      # remove .ax/ from a project (asks first; --yes in scripts)
```

To remove the headless binary itself, run its installer with `--uninstall`:

![install-slim.sh --uninstall](/screenshots/cli-installer-uninstall.png)

```bash
curl -fsSL https://getax.wenneker.io/install-slim.sh | sh -s -- --uninstall
```

`ax admin` keeps saved connections in `~/.ax-admin` and the pages it downloaded in `~/.ax-admin/ui/`. Remove that folder too if you no longer need them.

![ax admin connections: what ~/.ax-admin holds](/screenshots/cli-admin-connections.png)

Installed with Chocolatey, remove it with Chocolatey:

```powershell
choco uninstall ax-agent -y
```

Installed with Homebrew, remove it with Homebrew:

![Saved connections in ax admin, kept in ~/.ax-admin](/screenshots/ax-admin-connections.png)

![ax uninit --help](/screenshots/cli-help-uninit.png)

```bash
brew uninstall ax
```

To remove the separate `ax-admin` program, see [Separate ax-admin program (optional)](/guides/remote-admin/#separate-ax-admin-program-optional).

## Published versions

![ax version and ax doctor in a terminal](/screenshots/cli-version-doctor.png)

The installers install published GitHub releases. The latest published release is named at [getax.wenneker.io/releases/latest.txt](https://getax.wenneker.io/releases/latest.txt). Check your installation:

```bash
ax version
ax admin version
```

`ax version` ends in `(headless)`. `ax admin version` names the version of the interface in your `ax`. ax does not update itself: run the installer again to upgrade. The interface comes along with each new `ax`. To install a specific release, pass `--version` (`-Version` in PowerShell) or set `AX_VERSION`:

![ax statusline --help](/screenshots/cli-help-statusline.png)

![ax admin version](/screenshots/cli-admin-version.png)

```bash
curl -fsSL https://getax.wenneker.io/install-slim.sh | sh -s -- --version v2026.1.0
```

```powershell
$env:AX_VERSION = 'v2026.1.0'; irm https://getax.wenneker.io/install-slim.ps1 | iex
```

## Build ax yourself

Building from source is for when you need the current `main` tree instead of a published binary. A beginning install does not need this. See [Build it yourself](/guides/headless-ax/#build-it-yourself) for headless ax.

**Problems with an installation?** See [Troubleshooting](/troubleshooting/).

![Environments: the Ax an install connects to](/screenshots/ax-admin-page-system-environments.png)


![ax doctor: the first check when an installation misbehaves](/screenshots/cli-doctor.png)
