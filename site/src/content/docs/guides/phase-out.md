---
title: Headless ax and ax-admin
description: Ax is two programs, headless ax and ax-admin. The full ax and its built-in Command Center are no longer released.
---

Ax is two programs:

- **ax** (headless ax): the CLI and the MCP server, without a built-in interface.
- **ax-admin**, a separate application and the only visual interface.

The full ax is no longer released. That was the installation from `install.sh` and `install.ps1`, Homebrew, Chocolatey and npm, with the built-in Command Center (`ax web`), the desktop client (`ax desktop`) and `ax share`.

## What changed

| Before | Now |
|---|---|
| Full ax for Windows, macOS and Linux, with the Command Center built in | Not released any more |
| Headless ax as one of two builds | The one ax everywhere: Linux, macOS and Windows, on x64 and arm64, and in WSL2, containers, sandboxes and CI (`install-slim.sh`, `install-slim.ps1`, `ax-slim` images) |
| Command Center (`ax web`), desktop client (`ax desktop`), `ax share` | Not released any more |
| `ax-admin` as a separate application for a remote Ax | The only visual interface (`install-admin.sh`, `install-admin.ps1`) |

## What a release ships

- Headless ax for Linux, macOS and Windows, on x64 and arm64: six archives named `ax-slim-…`, and container images. The Linux binary is static and is also the one for WSL2. See [Headless ax](/guides/headless-ax/).
- `ax-admin` for Windows, macOS and Linux, on x64 and arm64: six archives named `ax-admin-…`. See [ax-admin](/guides/remote-admin/).

A release ships no archive of the full ax. `install.sh` and `install.ps1` install nothing: they print the installers of headless ax and `ax-admin`.

## If you have the full ax installed

It keeps running and receives no updates; `ax upgrade` finds nothing newer. Install headless ax and `ax-admin` beside it or in its place: see [Installation](/getting-started/installation/) and [Move from the full ax to headless ax](/troubleshooting/#move-from-the-full-ax-to-headless-ax). Project data in `.ax/` and user data in `~/.ax/` stay as they are.

## What stays the same

Headless ax keeps the CLI, MCP over stdio (`ax serve --mcp`), `ax mcp remote serve`, indexing, graph queries, policy, specs, sessions and the memory vault. Agents keep using the same MCP tools. Project data stays in each project's `.ax/` directory.

## From the Command Center to ax-admin

`ax-admin` connects to an Ax through its [remote MCP](/guides/remote-mcp/) address. A page appears when the connected server offers the tools for it.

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

Not in `ax-admin` today:

- the graph canvas
- the rule and skill editors
- reading and editing specs
- settings of the server
- policy review and policy sync
- model prices, the unresolved references list and the SonarQube page
- running ship, LSP or a shell command on the server

See [Limits](/guides/remote-admin/#limits) in the `ax-admin` guide for the current list.

## Documentation

This documentation is written for headless ax and `ax-admin`: each guide leads with the CLI command or MCP tool and names the `ax-admin` page where there is one.

The pages under **Full ax (not released)** in the sidebar describe what only the full ax has: the Command Center, the desktop client, `ax share`, the Cloudflare tunnel for the Command Center, the Obsidian vault and the Command Center pages for the standalone server with replicas (the server itself, `ax server`, is part of headless ax). They carry a notice at the top and stay available for installations that still run the full ax.
