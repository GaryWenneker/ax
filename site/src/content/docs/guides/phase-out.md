---
title: Headless ax and ax-admin
description: Ax is headless ax, and ax admin serves its visual interface, ax-admin. The full ax and its built-in Command Center are no longer released.
---

Ax is one program with one interface:

![install-admin.sh --help: the separate ax-admin program](/screenshots/cli-installer-admin-help.png)

- **ax** (headless ax): the CLI and the MCP server.
- **ax-admin**, the only visual interface. Headless ax serves it: run `ax admin`.

The full ax is no longer released. That was the installation from `install.sh` and `install.ps1`, Homebrew, npm and the earlier Chocolatey package of the full ax, with the built-in Command Center (`ax web`), the desktop client (`ax desktop`) and `ax share`.

![ax desktop --help](/screenshots/cli-help-desktop.png)

## What changed

| Before | Now |
|---|---|
| Full ax for Windows, macOS and Linux, with the Command Center built in | Not released any more |
| Headless ax as one of two builds | The one ax everywhere: Linux, macOS and Windows, on x64 and arm64, and in WSL2, containers, sandboxes and CI (`install-slim.sh`, `install-slim.ps1`, `ax-slim` images) |
| Command Center (`ax web`), desktop client (`ax desktop`), `ax share` | Not released any more |
| `ax-admin` as a separate application for a remote Ax | The only visual interface, started with `ax admin` from headless ax. The separate program stays available as an option |

## What a release ships

- Headless ax for Linux, macOS and Windows, on x64 and arm64: six archives named `ax-slim-…`, and container images. The Linux binary is static and is also the one for WSL2. See [Headless ax](/guides/headless-ax/).
- `ax-admin-ui.tar.gz`: the pages of the interface, which `ax admin` downloads on first start. See [`ax admin` in headless ax](/guides/remote-admin/#ax-admin-in-headless-ax).
- The [separate ax-admin program](/guides/remote-admin/#separate-ax-admin-program-optional) for Windows, macOS and Linux, on x64 and arm64: six archives named `ax-admin-…`, for a computer without `ax`.
- Six migration bundles named `ax-<platform>` (for example `ax-darwin-arm64.tar.gz`): the names the full ax's `ax upgrade` downloads. Each holds only headless ax, the same binary as the matching `ax-slim-…` archive.

A release ships no full ax. `install.sh` and `install.ps1` run the headless installer.

![install-slim.sh installing headless ax](/screenshots/cli-installer-run.png)

## If you have the full ax installed

The next install or update moves it to headless ax: `install-slim.sh`, `install-slim.ps1`, the old `install.sh` and `install.ps1` commands, and `ax upgrade` in the full ax all install headless ax in its place. The installers also remove the full ax's program folders and point agents at headless ax with `ax init --all`. Run `ax admin` for the visual interface. See [Move from the full ax to headless ax](/troubleshooting/#move-from-the-full-ax-to-headless-ax).

![ax upgrade --help](/screenshots/cli-help-upgrade.png)

Project data in `.ax/` and user data in `~/.ax/` stay as they are. Full and headless ax share one database schema; headless ax brings an older database up to date when it opens it.

![Initialize a project: MCP or CLI, no extras ticked](/screenshots/ax-admin-init-blade.png)

## What stays the same

Headless ax keeps the CLI, MCP over stdio (`ax serve --mcp`), `ax mcp remote serve`, indexing, graph queries, policy, specs, sessions and the memory vault. Agents keep using the same MCP tools. Project data stays in each project's `.ax/` directory.

![ax mcp remote serve --help: the server a cloud deploy runs](/screenshots/cli-help-mcp-remote-serve.png)

## From the Command Center to ax-admin

`ax-admin` connects to an Ax through its [remote MCP](/guides/remote-mcp/) address. A page appears when the connected server offers the tools for it.

![ax-admin — sync and rebuild index on a connected environment](/screenshots/ax-admin-operations.png)

| Command Center page | ax-admin page |
|---|---|
| Stats | Status |
| Search | Search |
| Nodes | Nodes |
| Graph: communities and most connected symbols | Insights |
| Files | Files |
| Memory | Memory |
| Logging | Logging |
| Savings | Usage |
| Rules: browse, and test which rules match a prompt | Rules |
| Skills: browse | Skills |
| Sync and re-index | Operations |

`ax-admin` also has Explore, Sessions and a Tools page that runs every tool the server offers.

![Users & roles: what a connection may do is decided by the server](/screenshots/ax-admin-page-system-settings-section-users-roles.png)

Not in `ax-admin` today:

![ax-admin Usage: plan limits according to Claude, the same week in ax's tokens, and the top threads](/screenshots/ax-admin-detail-usage-limits.png)

- the graph canvas
- the rule and skill editors
- reading and editing specs
- settings of the server
- policy review and policy sync
- model prices, the unresolved references list and the SonarQube page
- running ship, LSP or a shell command on the server

See [Limits](/guides/remote-admin/#limits) in the `ax-admin` guide for the current list.

![The Rules page with the list of rules](/screenshots/ax-admin-page-shared-rules.png)

## Documentation

This documentation is written for headless ax and `ax-admin`: each guide leads with the CLI command or MCP tool and names the `ax-admin` page where there is one.

![Settings > Command Center sign-ins](/screenshots/ax-admin-page-system-settings-section-command-center-sign-ins.png)

The pages under **Full ax (not released)** in the sidebar describe what only the full ax has: the Command Center, the desktop client, `ax share`, the Cloudflare tunnel for the Command Center, the Obsidian vault and the Command Center pages for the standalone server with replicas (the server itself, `ax server`, is part of headless ax). They carry a notice at the top and stay available for installations that still run the full ax.

![ax server --help](/screenshots/cli-help-server.png)
