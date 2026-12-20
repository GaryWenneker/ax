---
title: Expose Command Center with Cloudflare
description: Publish the local Ax Command Center on a public HTTPS name without opening the process to the network.
banner:
  content: |
    The Command Center is being phased out. <a href="/guides/phase-out/">ax-admin is the visual interface</a>.
---

Command Center listens on `127.0.0.1:7070`. A Cloudflare Tunnel can give that loopback server a public HTTPS name such as `https://admin.example.com`. The browser talks to Cloudflare. Cloudflare talks to Ax on this computer. Ax does not bind a public interface.

![Ax on this computer on the connect screen: a started environment with its pid, version, uptime and health](/screenshots/ax-admin-environments.png)

## Tunnel

Install `cloudflared`, then point a named tunnel at the local server:

![Local MCP controls with consistent spacing and dropdown chevron](/screenshots/cc-settings-remote-dark.png)

```bash
cloudflared tunnel --url http://127.0.0.1:7070
```

For a stable hostname, create a named tunnel in the Cloudflare dashboard and set the public hostname service to `http://127.0.0.1:7070`. Leave Ax on its loopback address.

![ax mcp remote init without flags writes .ax/remote-mcp.json and prints the key once and the serve command](/screenshots/cli-remote-init-defaults.png)

Cloudflare should send:

![ax mcp remote serve in a folder without a configuration names the places it looked and suggests ax mcp remote init](/screenshots/cli-remote-serve-no-config.png)

- `Host` set to the public hostname
- `X-Forwarded-Proto: https`
- the browser `Origin`, for example `https://admin.example.com`

Ax answers only for host names it knows. Add the public hostname to `~/.ax/config.json`, or start Ax with `AX_WEB_AUTH_ORIGIN=https://admin.example.com`:

![The quick start](/screenshots/ax-admin-environments-quick-start.png)

```json
{ "web": { "allowed_hosts": ["admin.example.com"] } }
```

Restart Command Center after changing the list. A request for any other host gets `403`. A cross-site request is rejected.

![A restart asks first](/screenshots/ax-admin-environments-confirm.png)

## Sign-in

Sign-in is off until you turn it on in **Settings → Security**. With sign-in off, the public address shows project data without a password. Turn **Require sign-in** on when the hostname is reachable beyond this computer.

![ax mcp remote login --help: the same sign-in from a terminal](/screenshots/cli-help-mcp-remote-login.png)

Ax treats a request as the local owner only when its network connection comes from this computer and no proxy header (`X-Forwarded-For`, `Forwarded`, `X-Forwarded-Proto` and similar) is present. Requests through the tunnel never count as the local owner, whatever their `Host` or `Origin`. Owner-only actions without a session (team and client access, Remote MCP setup, the vault drive, IDE installs, the agent terminal and the first password) work only from `http://127.0.0.1:7070` on this computer.

![ax mcp remote proxy --help: the bridge for an IDE that speaks only stdio](/screenshots/cli-help-mcp-remote-proxy.png)

Passkeys are tied to the address you register them on. Open the public `https://` origin in the browser and register the passkey there. A passkey created on `http://localhost:7070` does not work on the public name.

![An environment open with its commands](/screenshots/ax-admin-page-system-environments-open.png)

## What stays local

The graph, memory, and logs stay on this computer. The tunnel only forwards HTTP to Command Center. Replication and Remote MCP use their own configured URLs. They are not implied by the tunnel.

![ax mcp remote init --help: the configuration and the first API key](/screenshots/cli-help-mcp-remote-init.png)

After changing the hostname, reload Command Center on that hostname. A page still opened on localhost keeps talking to localhost.

![An environment in your list, running](/screenshots/ax-admin-environments-page.png)