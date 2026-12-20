---
title: Desktop Client
description: Native wgpu Command Center (egui/eframe) that embeds ax-web in-process.
banner:
  content: |
    This page describes part of the full ax, which is no longer released. <a href="/guides/phase-out/">ax-admin is the visual interface</a>.
---

**ax** ships a browser Command Center via `ax web`. The **desktop client** is a separate native window (`egui` / `eframe` over **wgpu**) that embeds the same `ax-web` server in-process and talks to the identical `/api` JSON + SSE surface — no browser required.

![ax web --help](/screenshots/cli-help-web.png)

## When to use it

| Client | Best for |
|--------|----------|
| `ax web` | Full CSS UI, Agent PTY terminal, share/LAN |
| `ax desktop` | Local GPU window, offline-friendly, same APIs without a browser |

Both read the same project graph (`.ax/ax.db`), policy, usage DB, MCP verbose logs, and Ship config.

![Initialize a project: MCP or CLI, no extras ticked](/screenshots/ax-admin-init-blade.png)

## Prerequisites

1. Indexed project: `ax index` (or `ax init` then index) so `<root>/.ax/ax.db` exists.
2. A machine with a working wgpu backend (DirectX 12 / Vulkan / Metal).

## Quick start

```bash
ax desktop
ax desktop --port 17070
```

If a newer GitHub release exists, `ax desktop` prints the same update notice as `ax web` before the window stays open.

![ax desktop --help](/screenshots/cli-help-desktop.png)

Or from a checkout of the ax repo (standalone binary):

![Project browser — browse your disk for indexed ax projects, filter, initialize, and switch workspace](/screenshots/cc-project-browser-dark.png)

```bash
cargo run -p ax-desktop-client -- .
cargo run -p ax-desktop-client -- /path/to/project --port 17070 --bind 127.0.0.1
```

Release build of the standalone binary (this workspace uses `target-dev/`):

![Settings > Skills and rules in AX Admin](/screenshots/ax-admin-page-system-settings-section-skills-rules.png)

```bash
cargo build --release -p ax-desktop-client
./target-dev/release/ax-desktop . --port 17070
```

On start you should see:

![ax isn't running · Start ax, with the folder and port of the environment](/screenshots/ax-admin-start-ax.png)

```text
ax desktop  starting embedded ax-web on http://127.0.0.1:17070
  Graph + policy: <canonical project path>
```

The window title is **ax — Command Center (desktop)**. Closing it stops the embedded server.

![Settings > Command Center sign-ins](/screenshots/ax-admin-page-system-settings-section-command-center-sign-ins.png)

## Flags

| Argument / flag | Default | Description |
|-----------------|---------|-------------|
| `[path]` | current directory | Project root containing `.ax/ax.db` |
| `--port` | `7070` | Listen port for the embedded `ax-web` server |
| `--bind` | `127.0.0.1` | Bind address. Anything other than loopback needs Command Center sign-in, or the server refuses to start |
| `--allow-anonymous-lan` | off | Start on a non-loopback `--bind` without sign-in (also `AX_WEB_ALLOW_ANONYMOUS_LAN=1`). Anyone who can reach the address can read and change the project |

## Pages

The sidebar mirrors the browser route model:

![Settings > This browser: theme, accent and mode](/screenshots/ax-admin-page-system-settings-section-this-browser.png)

- **Stats**, **Nodes**, **Graph** (force layout + SSE stream), **Files**, **Search**, **Memory**
- **Unresolved** (reconcile + LSP enrich)
- **Savings**, **Prices**
- **Ship** (Command Center evaluate / SSE pipeline)
- **Settings**, **Logging** (MCP verbose SSE + filters + inspector)
- **Policy** rules and skills (read/browse)
- **Agent** — session metadata stub; interactive PTY stays in `ax web` for now

## Architecture

```mermaid
flowchart LR
  Desktop[ax-desktop egui/wgpu] -->|HTTP JSON| Api[ax-web axum]
  Desktop -->|SSE| Api
  Api --> Db[".ax graph / policy / usage / logs"]
```

The desktop process owns the listener. You do **not** need a separate `ax web` for the native client (you can still run `ax web` on another port for the browser).

![Add connection with Browser sign-in: client ID, write and admin access](/screenshots/ax-admin-detail-browser-sign-in-form.png)

## Related

- [Command Center](/guides/command-center/) — quality gates and `ax ship`
- [Token savings](/guides/token-savings/) — Savings / Prices data
- [MCP Logging & Quality](/guides/mcp-quality/) — Logging page source
- [CLI reference — ax web](/reference/cli/#ax-web-path) — browser UI
