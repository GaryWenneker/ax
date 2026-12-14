---
title: Get Started
description: Install ax, index a project, connect an agent over MCP and optionally open the interface with ax admin.
---

Install `ax`, connect your agent over MCP, and run `ax init` in your project. `ax` is headless: the knowledge graph, memory vault, policy engine and Logging / Quality (MCP and CLI) run in one binary, and you reach them through the CLI and the MCP server. The visual interface comes with it: run [`ax admin`](/guides/remote-admin/). Building from source is a separate path at the bottom of [Installation](/getting-started/installation/#build-ax-yourself).

![install-slim.sh installing headless ax](/screenshots/cli-installer-run.png)

## 1. Install the CLI

No Node.js required. Pick the line for your system.

![The installed ax](/screenshots/cli-installer-version.png)

**Linux, macOS and WSL2** — headless ax (x64 and arm64):

```bash
curl -fsSL https://getax.wenneker.io/install-slim.sh | sh
```

**Windows** — headless ax, in PowerShell:

![The PowerShell installer](/screenshots/install-slim-ps1-rollback.png)

```powershell
irm https://getax.wenneker.io/install-slim.ps1 | iex
```

Open a **new terminal** after install so `PATH` updates. The visual interface needs no install of its own: `ax admin` starts it (step 4).

![ax version in a new terminal](/screenshots/cli-version.png)

**WSL2:** to run ax inside WSL, use the shell installer there and keep your projects on the Linux filesystem. See [WSL2 on Windows](/guides/headless-ax/#wsl2-on-windows).

![install-slim.sh --help](/screenshots/cli-installer-help.png)

## 2. Connect your agent over MCP

```bash
ax install
ax install --yes          # non-interactive
```

Configures Claude Code, Cursor, Codex CLI, opencode, Hermes Agent, Gemini CLI, Antigravity IDE, and Kiro with the ax MCP server (`ax serve --mcp`). This step does **not** index code. Restart your agent afterwards so it loads the MCP config.

![ax install --yes](/screenshots/cli-install-yes.png)

The headless installer (`install-slim.sh`) does not configure agents by itself; `ax install` is the step that does. To write the MCP entry by hand, see [Integrations — Manual setup](/reference/integrations/#manual-setup). An agent on another machine connects through [Remote MCP](/guides/remote-mcp/).

![ax install --target cursor](/screenshots/cli-install-target.png)

## 3. Initialize your project

```bash
cd your-project && ax init
```

After `ax install`, run `ax init` in each directory where you want to use ax. Repeat it for every other directory. You do not need `ax init --all`.

![ax init in a project](/screenshots/cli-init.png)

`ax init` creates `.ax/`, builds the knowledge graph, and installs git hooks (sync, ship evaluate, memory capture). It asks which stacks and which IDEs to set up. Your agent uses ax tools automatically when `.ax/` exists.

![ax status after ax init](/screenshots/cli-status.png)

## 4. Optional — open the interface with ax admin

![ax-admin: the Overview of a connected project](/screenshots/ax-admin-page-overview.png)

ax-admin is the visual interface. It comes with headless ax. Start it on your own computer:

![ax admin --help](/screenshots/cli-help-admin.png)

```bash
ax admin
```

The first start downloads the pages of the interface and opens your browser. The interface needs two things from the Ax it connects to:

![The connect screen: address and key](/screenshots/ax-admin-connect.png)

- `ax mcp remote serve` running for the project. [Remote MCP](/guides/remote-mcp/) covers its configuration and how to make it reachable.
- The project MCP address and an API key (or a browser sign-in). [ax-admin](/guides/remote-admin/) covers the connect screen and the admin grant that the Operations, Files, Usage and Logging pages need.

Enter the address and key on the connect screen. You can search the graph, browse rules and skills, search memory, view usage and read MCP logs from there.

![Search in AX Admin](/screenshots/ax-admin-page-code-search.png)

Next: [Your First Graph](/getting-started/your-first-graph/), [Memory vault](/guides/memory/), or full [Installation](/getting-started/installation/) options.


![The memory vault in AX Admin](/screenshots/ax-admin-page-memory-vault.png)