---
name: setup
description: Install the ax program on this machine and connect it to Claude Code. Use when the user asks to set up, install, connect or repair ax.
---

# Set up ax

ax is a command-line program and MCP server. It indexes a code base into a local knowledge graph and serves it to coding agents, with policy rules and a memory that lasts across sessions. This plugin holds no program of its own: the steps below install the released one and connect it to Claude Code.

Steps 2, 3 and 4 change this machine. Before each of them, tell the user in one or two sentences what it will do, and go on when they agree.

## 1. Look for ax

Run `ax version`. When it prints a version, ax is installed: go to step 3.

## 2. Install the released program

Run the installer for this system:

- macOS, Linux and WSL2: `curl -fsSL https://getax.wenneker.io/install-slim.sh | sh`
- Windows, in PowerShell: `irm https://getax.wenneker.io/install-slim.ps1 | iex`

The installer downloads the release for this system from GitHub and checks it against the checksum file of that release. When cosign or a signed-in `gh` is installed, it checks the signature of the release too. It ends by naming the folder it put `ax` in, and says so when that folder is not on `PATH`.

Run `ax version` again. When the shell does not find `ax`, use the full path the installer printed for the next steps, and tell the user which folder to add to `PATH`.

## 3. Connect ax to Claude Code

In the root folder of the user's project, run:

```bash
ax install --yes --target claude
```

It writes three things:

- the MCP server `ax` in `~/.claude.json`;
- the hooks and the status line of ax in `~/.claude/settings.json` (add `--no-statusline` when the user wants to keep their own status line);
- `.mcp.json` in the current folder, so that this project starts the server.

## 4. Index the project

Ask the user whether to index this project now. When they agree, run `ax init --non-interactive` in its root folder. It builds the index in `.ax/` and writes the instruction files that agents read, such as `AGENTS.md` and `.claude/rules/ax.md`.

## 5. Report

Tell the user which version is installed, which files were written, and that Claude Code has to be restarted before the ax tools appear. After the restart, `/mcp` lists the server `ax`.

When a step fails, show the user the message of the command and stop. The installation guide is at https://getax.wenneker.io/getting-started/installation/.
