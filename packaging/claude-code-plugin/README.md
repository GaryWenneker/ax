# ax for Claude Code

ax is a command-line program and MCP server. It indexes a code base into a local knowledge graph and serves it to coding agents, with policy rules and a memory that lasts across sessions.

This plugin holds no program. It adds one skill, `/ax:setup`, which installs the released ax program on your machine and connects it to Claude Code.

## Install

```bash
claude plugin marketplace add GaryWenneker/ax --sparse .claude-plugin packaging/claude-code-plugin
claude plugin install ax@getax
```

`--sparse` keeps the download to the folders of this plugin and the files in the root of the repository, a few megabytes; without it Claude Code clones the whole ax repository, hundreds of megabytes. Then run `/ax:setup` and restart Claude Code when it has finished.

## What the setup does

1. Runs `ax version` to see whether ax is installed.
2. If it is not, runs the installer of ax for your system. The installer downloads the release from GitHub and checks it against the checksum file of that release.
3. Runs `ax install --yes --target claude`. That writes the MCP server `ax` to `~/.claude.json`, the hooks and the status line of ax to `~/.claude/settings.json`, and `.mcp.json` to the current folder.
4. Asks whether to index the current project, and runs `ax init --non-interactive` when you agree.

It tells you what each step will do before it runs it.

## Remove

`ax uninstall` takes the ax entries out of the agent configuration again. `/plugin uninstall ax` removes this plugin.

Documentation: https://getax.wenneker.io/getting-started/installation/
