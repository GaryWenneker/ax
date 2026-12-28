# ax for Codex

ax is a command-line program and MCP server. It indexes a code base into a local knowledge graph and serves it to coding agents, with policy rules and a memory that lasts across sessions.

This plugin holds no program, no MCP server entry and no hook. It adds one skill, `setup`, which installs the released ax program on your machine and connects it to Codex.

## Install

```bash
codex plugin marketplace add GaryWenneker/ax --sparse .agents/plugins --sparse packaging/codex-plugin
codex plugin add ax@getax
```

`--sparse` keeps the download to the folders of this plugin and the files in the root of the repository, a few megabytes; without it Codex clones the whole ax repository, hundreds of megabytes. Start a new Codex session and ask it to set up ax.

## What the setup does

1. Runs `ax version` to see whether ax is installed.
2. If it is not, runs the installer of ax for your system. The installer downloads the release from GitHub and checks it against the checksum file of that release.
3. Runs `ax install --yes --target codex`. That writes the MCP server `ax` to `~/.codex/config.toml` and the read-guard hook of ax to `~/.codex/hooks.json`. Codex asks you to trust the hook: run `/hooks` once.
4. Asks whether to index the current project, and runs `ax init --non-interactive` when you agree.

It tells you what each step will do before it runs it.

## Remove

`ax uninstall` takes the ax entries out of the agent configuration again.

Documentation: https://getax.wenneker.io/getting-started/installation/
