---
title: Integrations
description: Supported agents, and manual MCP setup.
---

`ax install`, the interactive installer, auto-detects supported agents and wires the ax MCP server. For agents that use an instructions file, it also writes a short marker-fenced ax section so subagents learn the `ax explore` workflow; `ax uninstall` removes it.

## Supported agents

![ax install --help](/screenshots/cli-help-install.png)

- **Claude Code**
- **Cursor**
- **Codex CLI**
- **opencode**
- **Hermes Agent** — writes `mcp_servers.ax` and adds `mcp-ax` to `platform_toolsets.cli` in `~/.hermes/config.yaml` (or `$HERMES_HOME/config.yaml`). Other servers, toolsets and comments stay as written; `ax uninstall` removes only those two entries.
- **Gemini CLI**
- **Antigravity IDE**
- **Kiro**
- **VS Code (Copilot Chat)** — writes the workspace-local `.vscode/mcp.json` (root key `servers`, per VS Code's native MCP config format).
- **Windsurf (Cascade)** — writes `~/.codeium/windsurf/mcp_config.json` (global only — Windsurf has no project-level MCP config).
- **Zed** — writes `context_servers` in Zed's `settings.json` (`%APPDATA%\Zed\settings.json` on Windows, `~/.config/zed/settings.json` on macOS/Linux).

The installer only adds or replaces its own `ax` entry and keeps every other key in the file. A config file it cannot parse (for example a strict JSON file with a comment or a trailing comma), or one whose server list is not a JSON object, is left untouched: that agent's install fails with a message naming the file, so you can fix it and run the install again. Zed settings, VS Code `.vscode/mcp.json` and `opencode.jsonc` may contain comments and trailing commas. ax reads such a file, but never rewrites it, since that would drop the comments: the file stays byte-for-byte as it was, and that agent's install fails with a message naming the file. Add the `ax` entry by hand, or remove the comments and trailing commas and run the install again.

Run `ax install` — see [Installation](/getting-started/installation/#3-run-ax-install) for non-interactive flags. `install-slim.sh` and `install-slim.ps1` install only the binary, so you run `ax install` yourself.

VS Code, Windsurf, and Zed are MCP-only integrations — these editors have no CLI of their own to run as a background agent (unlike Claude Code, Cursor, Codex, opencode, or Gemini CLI), so `ax install` wires the MCP server only. Connect one of them with `ax install --target vscode` (or `windsurf`, `zed`). The full ax, which is no longer released, can also show its Command Center inside the editor; see [Command Center inside your IDE](/guides/command-center/#command-center-inside-your-ide).

For agents that cannot use MCP, `ax install --mode cli-only` still writes instruction rules/skills for every supported IDE (and shared `AGENTS.md`) without MCP configs — see [CLI-only mode](/guides/cli-only/). From **ax 8.4.4**, those CLI graph/policy/memory commands still write inbound/outbound Logging rows (same daily verbose file as MCP) — see [MCP Logging & Quality](/guides/mcp-quality/#directions-inbound-outbound-internal).

## Manual setup

![ax mcp remote init without flags writes .ax/remote-mcp.json and prints the key once and the serve command](/screenshots/cli-remote-init-defaults.png)

Install the CLI globally (any method from [Installation](/getting-started/installation/)), then add the MCP server to `~/.claude.json`:

```json
{
  "mcpServers": {
    "ax": {
      "type": "stdio",
      "command": "ax",
      "args": ["serve", "--mcp"]
    }
  }
}
```

Optionally auto-allow ax tools in `~/.claude/settings.json`:

```json
{
  "permissions": {
    "allow": [
      "mcp__ax__*"
    ]
  }
}
```

:::tip
Cursor launches MCP subprocesses with the wrong working directory. The installer injects `--path` for you; if you configure Cursor manually, pass the project path explicitly.
:::
